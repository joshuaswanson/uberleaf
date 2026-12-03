//! TeX Live packages fetched on demand from the frozen TeX Live 2023 archive and
//! unpacked into a local texmf tree.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::texlive::SearchKind;

pub const MIRROR: &str = "https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2023/tlnet-final";

/// Subtrees whose files TeX, pdfTeX and BibTeX look up; nothing else is worth indexing.
const INDEXED: &[&str] = &["tex/", "fonts/", "bibtex/"];

/// Files TeX Live generates at install time rather than ships in a package.
const GENERATED: &[(&str, &[u8], bool)] = &[
    ("fonts/map/pdftex/updmap/pdftex.map", include_bytes!("../texmf-generated/pdftex.map.gz"), true),
    ("tex/generic/config/language.dat", include_bytes!("../texmf-generated/language.dat"), false),
    ("tex/generic/config/language.def", include_bytes!("../texmf-generated/language.def"), false),
];

/// Packages the LaTeX format reads while it is being built, fetched together up front.
pub const FORMAT_PACKAGES: &[&str] = &[
    "tex-ini-files", "latex", "l3kernel", "cm", "unicode-data", "latex-fonts", "atveryend",
    "atbegshi", "knuth-lib", "babel", "hyphen-base", "dehyph-exptl", "hyphen-afrikaans",
    "hyph-utf8", "hyphen-ancientgreek", "hyphen-armenian", "hyphen-basque", "hyphen-belarusian",
    "hyphen-bulgarian", "hyphen-catalan", "hyphen-chinese", "hyphen-churchslavonic",
    "hyphen-coptic", "hyphen-croatian", "hyphen-czech", "hyphen-danish", "hyphen-dutch",
    "hyphen-english", "hyphen-esperanto", "hyphen-estonian", "hyphen-ethiopic", "hyphen-finnish",
    "hyphen-french", "hyphen-friulan", "hyphen-galician", "hyphen-georgian", "hyphen-german",
    "dehyph", "hyphen-greek", "hyphen-hungarian", "hyphen-icelandic", "hyphen-indic",
    "hyphen-indonesian", "hyphen-interlingua", "hyphen-irish", "hyphen-italian", "hyphen-kurmanji",
    "hyphen-latin", "hyphen-latvian", "hyphen-lithuanian", "hyphen-macedonian", "hyphen-mongolian",
    "hyphen-norwegian", "hyphen-occitan", "hyphen-piedmontese", "hyphen-polish",
    "hyphen-portuguese", "hyphen-romanian", "hyphen-romansh", "hyphen-russian", "ruhyphen",
    "hyphen-sanskrit", "hyphen-serbian", "hyphen-slovak", "hyphen-slovenian", "hyphen-spanish",
    "hyphen-swedish", "hyphen-thai", "hyphen-turkish", "hyphen-turkmen", "hyphen-ukrainian",
    "ukrhyph", "hyphen-uppersorbian", "hyphen-welsh", "pdftex", "firstaid",
];

#[derive(Clone, Debug)]
pub enum FetchEvent {
    Downloading(String),
    Installed(String),
    Failed(String, String),
}

pub type FetchListener = Arc<dyn Fn(FetchEvent) + Send + Sync>;

struct Index {
    by_name: HashMap<String, Vec<(String, u32)>>,
    packages: Vec<String>,
}

pub struct Remote {
    mirror: String,
    cache: PathBuf,
    root: PathBuf,
    index: OnceLock<Result<Index, String>>,
    installed: Mutex<HashSet<String>>,
    failed: Mutex<HashSet<String>>,
    busy: Mutex<()>,
    listener: FetchListener,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(120))
        .user_agent(concat!("uberleaf/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let response = agent().get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut bytes = Vec::new();
    response.into_reader().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Turns a tlpdb runfile path into a path inside the texmf tree.
fn tree_path(runfile: &str) -> Option<&str> {
    runfile.strip_prefix("RELOC/").or_else(|| runfile.strip_prefix("texmf-dist/"))
}

fn parse_tlpdb(text: impl BufRead) -> Index {
    let mut by_name: HashMap<String, Vec<(String, u32)>> = HashMap::new();
    let mut packages = Vec::new();
    let mut in_runfiles = false;
    for line in text.lines().map_while(Result::ok) {
        if let Some(name) = line.strip_prefix("name ") {
            packages.push(name.to_string());
            in_runfiles = false;
        } else if line.starts_with("runfiles") {
            in_runfiles = true;
        } else if let Some(file) = line.strip_prefix(' ') {
            if !in_runfiles {
                continue;
            }
            let file = file.split(' ').next().unwrap_or(file);
            let Some(path) = tree_path(file) else { continue };
            if !INDEXED.iter().any(|subtree| path.starts_with(subtree)) {
                continue;
            }
            let base = path.rsplit('/').next().unwrap_or(path).to_string();
            by_name.entry(base).or_default().push((path.to_string(), packages.len() as u32 - 1));
        } else {
            in_runfiles = false;
        }
    }
    Index { by_name, packages }
}

impl Remote {
    /// A repository unpacking into `cache/texmf`; `listener` hears about every download.
    pub fn new(cache: PathBuf, listener: FetchListener) -> Remote {
        let root = cache.join("texmf");
        let installed = std::fs::read_to_string(root.join("installed.txt"))
            .map(|text| text.lines().map(str::to_string).collect())
            .unwrap_or_default();
        Remote {
            mirror: MIRROR.to_string(),
            cache,
            root,
            index: OnceLock::new(),
            installed: Mutex::new(installed),
            failed: Mutex::new(HashSet::new()),
            busy: Mutex::new(()),
            listener,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes the files TeX Live would have generated at install time, once.
    pub fn ensure_generated(&self) -> Vec<String> {
        let mut written = Vec::new();
        for (path, bytes, gzipped) in GENERATED {
            let target = self.root.join(path);
            if target.exists() {
                continue;
            }
            let data = if *gzipped {
                let mut out = Vec::new();
                if flate2::read::GzDecoder::new(*bytes).read_to_end(&mut out).is_err() {
                    continue;
                }
                out
            } else {
                bytes.to_vec()
            };
            if let Some(dir) = target.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if std::fs::write(&target, data).is_ok() {
                written.push(path.to_string());
            }
        }
        written
    }

    fn index(&self) -> Result<&Index, String> {
        self.index
            .get_or_init(|| {
                let cached = self.cache.join("texlive-2023.tlpdb");
                if let Ok(file) = std::fs::File::open(&cached) {
                    return Ok(parse_tlpdb(BufReader::new(file)));
                }
                (self.listener)(FetchEvent::Downloading("the TeX Live package list".into()));
                let packed = download(&format!("{}/tlpkg/texlive.tlpdb.xz", self.mirror))?;
                let mut text = Vec::new();
                xz2::read::XzDecoder::new(packed.as_slice())
                    .read_to_end(&mut text)
                    .map_err(|e| e.to_string())?;
                let _ = std::fs::create_dir_all(&self.cache);
                let partial = cached.with_extension("part");
                if std::fs::write(&partial, &text).is_ok() {
                    let _ = std::fs::rename(&partial, &cached);
                }
                Ok(parse_tlpdb(text.as_slice()))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The package that ships `name` in one of `kind`'s subtrees, if TeX Live has one.
    pub fn package_for(&self, name: &str, kind: SearchKind) -> Option<String> {
        let index = self.index().ok()?;
        let base = name.rsplit('/').next().unwrap_or(name);
        let suffix = if name.contains('/') { format!("/{name}") } else { String::new() };
        let candidates = index.by_name.get(base)?;
        kind.subtrees().iter().find_map(|subtree| {
            candidates
                .iter()
                .find(|(path, _)| path.starts_with(subtree) && path.ends_with(&suffix))
                .map(|(_, package)| index.packages[*package as usize].clone())
        })
    }

    pub fn is_installed(&self, package: &str) -> bool {
        self.installed.lock().unwrap().contains(package)
    }

    /// Downloads and unpacks a package, returning the tree paths of the files it added.
    pub fn install(&self, package: &str) -> Result<Vec<String>, String> {
        let _guard = self.busy.lock().unwrap();
        self.install_locked(package)
    }

    fn install_locked(&self, package: &str) -> Result<Vec<String>, String> {
        if self.is_installed(package) {
            return Ok(Vec::new());
        }
        if self.failed.lock().unwrap().contains(package) {
            return Err(format!("{package} could not be downloaded"));
        }
        (self.listener)(FetchEvent::Downloading(package.to_string()));
        let result = self.fetch_and_unpack(package);
        match &result {
            Ok(_) => {
                self.installed.lock().unwrap().insert(package.to_string());
                if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(self.root.join("installed.txt")) {
                    let _ = writeln!(log, "{package}");
                }
                (self.listener)(FetchEvent::Installed(package.to_string()));
            }
            Err(error) => {
                self.failed.lock().unwrap().insert(package.to_string());
                (self.listener)(FetchEvent::Failed(package.to_string(), error.clone()));
            }
        }
        result
    }

    fn fetch_and_unpack(&self, package: &str) -> Result<Vec<String>, String> {
        let packed = download(&format!("{}/archive/{package}.tar.xz", self.mirror))?;
        unpack(&packed, &self.root)
    }

    /// Fetches several packages at once, for the files a first format build needs.
    pub fn prefetch(self: &Arc<Self>, packages: &[&str]) -> Vec<(String, Vec<String>)> {
        let wanted: Vec<String> = packages.iter().filter(|p| !self.is_installed(p)).map(|p| p.to_string()).collect();
        let results = Arc::new(Mutex::new(Vec::new()));
        let queue = Arc::new(Mutex::new(wanted));
        let workers: Vec<_> = (0..6)
            .map(|_| {
                let remote = self.clone();
                let queue = queue.clone();
                let results = results.clone();
                std::thread::spawn(move || loop {
                    let Some(package) = queue.lock().unwrap().pop() else { break };
                    (remote.listener)(FetchEvent::Downloading(package.clone()));
                    match remote.fetch_and_unpack(&package) {
                        Ok(files) => results.lock().unwrap().push((package, files)),
                        Err(error) => (remote.listener)(FetchEvent::Failed(package, error)),
                    }
                })
            })
            .collect();
        for worker in workers {
            let _ = worker.join();
        }
        let results = std::mem::take(&mut *results.lock().unwrap());
        let mut installed = self.installed.lock().unwrap();
        if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(self.root.join("installed.txt")) {
            for (package, _) in &results {
                installed.insert(package.clone());
                let _ = writeln!(log, "{package}");
            }
        }
        results
    }
}

/// Unpacks a TeX Live container's texmf files under `root`, skipping its tlpobj metadata.
fn unpack(packed: &[u8], root: &Path) -> Result<Vec<String>, String> {
    let mut archive = tar::Archive::new(xz2::read::XzDecoder::new(packed));
    let mut written = Vec::new();
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        let Some(relative) = tree_path(&path).or(Some(path.as_str())).filter(|p| INDEXED.iter().any(|s| p.starts_with(s))) else {
            continue;
        };
        let generated = GENERATED.iter().any(|(path, _, _)| *path == relative);
        if generated || relative.split('/').any(|part| part == ".." || part.is_empty()) {
            continue;
        }
        let target = root.join(relative);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
        let partial = target.with_extension("uberleaf-part");
        std::fs::write(&partial, &data).map_err(|e| e.to_string())?;
        std::fs::rename(&partial, &target).map_err(|e| e.to_string())?;
        written.push(relative.to_string());
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_runfiles_only() {
        let tlpdb = "name latex\ncategory Package\ndocfiles size=1\n RELOC/doc/latex/base/manual.pdf\nrunfiles size=2\n RELOC/tex/latex/base/article.cls\n RELOC/makeindex/latex/gind.ist\n\nname cm\nrunfiles size=1\n texmf-dist/fonts/tfm/public/cm/cmr10.tfm\n";
        let index = parse_tlpdb(tlpdb.as_bytes());
        assert_eq!(index.by_name["article.cls"], vec![("tex/latex/base/article.cls".to_string(), 0)]);
        assert_eq!(index.by_name["cmr10.tfm"][0].1, 1);
        assert!(!index.by_name.contains_key("manual.pdf"));
        assert!(!index.by_name.contains_key("gind.ist"));
    }
}
