use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Kinds of files TeX and pdfTeX look up, each with kpathsea's search subtrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchKind {
    Tex,
    Tfm,
    Vf,
    Map,
    Enc,
    Type1,
    TrueType,
    OpenType,
}

impl SearchKind {
    pub(crate) fn subtrees(self) -> &'static [&'static str] {
        match self {
            SearchKind::Tex => &["tex/latex/", "tex/generic/", "tex/"],
            SearchKind::Tfm => &["fonts/tfm/"],
            SearchKind::Vf => &["fonts/vf/"],
            SearchKind::Map => &["fonts/map/pdftex/", "fonts/map/"],
            SearchKind::Enc => &["fonts/enc/"],
            SearchKind::Type1 => &["fonts/type1/"],
            SearchKind::TrueType => &["fonts/truetype/"],
            SearchKind::OpenType => &["fonts/opentype/"],
        }
    }
}

type Listing = HashMap<String, Vec<(String, PathBuf)>>;

fn read_ls_r(files: &mut Listing, tree: &Path) {
    let Ok(listing) = std::fs::read_to_string(tree.join("ls-R")) else { return };
    let mut dir = String::new();
    for line in listing.lines() {
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        if let Some(d) = line.strip_suffix(':') {
            dir = d.trim_start_matches("./").to_string();
            if !dir.is_empty() {
                dir.push('/');
            }
            continue;
        }
        let relative = format!("{dir}{line}");
        let entries = files.entry(line.to_string()).or_default();
        if !entries.iter().any(|(r, _)| *r == relative) {
            entries.push((relative.clone(), tree.join(&relative)));
        }
    }
}

fn newest_installation() -> Option<PathBuf> {
    let mut years: Vec<PathBuf> = std::fs::read_dir("/usr/local/texlive")
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.parse::<u32>().is_ok()))
        .collect();
    years.sort();
    years.pop()
}

/// An index of TeX Live trees built from their `ls-R` databases, optionally backed by
/// packages downloaded on demand when a file is in none of them.
pub struct TexLive {
    /// File name to (tree-relative path, absolute path), in tree priority order.
    files: RwLock<Listing>,
    local: bool,
    #[cfg(feature = "fetch")]
    remote: Option<std::sync::Arc<crate::packages::Remote>>,
}

impl TexLive {
    /// Indexes the trees of the newest TeX Live under /usr/local/texlive.
    pub fn discover() -> Option<TexLive> {
        let root = newest_installation()?;
        let trees = ["texmf-config", "texmf-var", "texmf-dist"].map(|t| root.join(t));
        Some(TexLive::from_trees(&trees))
    }

    pub fn from_trees(trees: &[PathBuf]) -> TexLive {
        let mut files = Listing::new();
        for tree in trees {
            read_ls_r(&mut files, tree);
        }
        TexLive {
            local: !files.is_empty(),
            files: RwLock::new(files),
            #[cfg(feature = "fetch")]
            remote: None,
        }
    }

    /// Uses a local TeX Live when there is one and `use_local` allows it, and downloads
    /// whatever else is needed from TeX Live 2023 into `cache`.
    #[cfg(feature = "fetch")]
    pub fn with_downloads(cache: PathBuf, use_local: bool, listener: crate::packages::FetchListener) -> TexLive {
        let mut files = Listing::new();
        if let Some(root) = use_local.then(newest_installation).flatten() {
            for tree in ["texmf-config", "texmf-var", "texmf-dist"] {
                read_ls_r(&mut files, &root.join(tree));
            }
        }
        let remote = std::sync::Arc::new(crate::packages::Remote::new(cache, listener));
        let generated = remote.ensure_generated();
        let texlive = TexLive {
            local: !files.is_empty(),
            files: RwLock::new(files),
            remote: Some(remote.clone()),
        };
        read_ls_r(&mut texlive.files.write().unwrap(), remote.root());
        texlive.add(remote.root(), &generated);
        texlive
    }

    /// Whether files come from a TeX Live installed on this computer.
    pub fn is_local(&self) -> bool {
        self.local
    }

    /// Records files newly written under `tree`, in memory and in the tree's `ls-R`.
    #[cfg(feature = "fetch")]
    fn add(&self, tree: &Path, relatives: &[String]) {
        use std::io::Write;
        if relatives.is_empty() {
            return;
        }
        let mut files = self.files.write().unwrap();
        let mut listing = String::new();
        for relative in relatives {
            let (dir, name) = relative.rsplit_once('/').unwrap_or(("", relative));
            let entries = files.entry(name.to_string()).or_default();
            if !entries.iter().any(|(r, _)| r == relative) {
                entries.push((relative.clone(), tree.join(relative)));
            }
            listing.push_str(&format!("./{dir}:\n{name}\n"));
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(tree.join("ls-R")) {
            let _ = file.write_all(listing.as_bytes());
        }
    }

    /// Fetches the packages a LaTeX format build reads, several at a time.
    #[cfg(feature = "fetch")]
    pub fn prefetch_format(&self) {
        let Some(remote) = &self.remote else { return };
        if self.local {
            return;
        }
        for (_, files) in remote.prefetch(crate::packages::FORMAT_PACKAGES) {
            self.add(remote.root(), &files);
        }
    }

    fn lookup(&self, name: &str, kind: SearchKind) -> Option<PathBuf> {
        let base = name.rsplit('/').next().unwrap_or(name);
        let files = self.files.read().unwrap();
        let candidates = files.get(base)?;
        let suffix = if name.contains('/') { format!("/{name}") } else { String::new() };
        kind.subtrees().iter().find_map(|subtree| {
            candidates
                .iter()
                .find(|(relative, _)| relative.starts_with(subtree) && relative.ends_with(&suffix))
                .map(|(_, path)| path.clone())
        })
    }

    pub fn find(&self, name: &str, kind: SearchKind) -> Option<PathBuf> {
        if let Some(path) = self.lookup(name, kind) {
            return Some(path);
        }
        #[cfg(feature = "fetch")]
        if let Some(remote) = &self.remote {
            let package = remote.package_for(name, kind)?;
            if !remote.is_installed(&package) {
                let files = remote.install(&package).ok()?;
                self.add(remote.root(), &files);
            }
            return self.lookup(name, kind);
        }
        None
    }

    pub fn read(&self, name: &str, kind: SearchKind) -> Option<Vec<u8>> {
        std::fs::read(self.find(name, kind)?).ok()
    }
}
