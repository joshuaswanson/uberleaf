use std::collections::HashMap;
use std::path::{Path, PathBuf};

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
    fn subtrees(self) -> &'static [&'static str] {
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

/// An index of TeX Live trees built from their `ls-R` databases.
pub struct TexLive {
    /// File name to (tree-relative path, absolute path), in tree priority order.
    files: HashMap<String, Vec<(String, PathBuf)>>,
}

impl TexLive {
    /// Indexes the trees of the newest TeX Live under /usr/local/texlive.
    pub fn discover() -> Option<TexLive> {
        let mut years: Vec<PathBuf> = std::fs::read_dir("/usr/local/texlive")
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.parse::<u32>().is_ok()))
            .collect();
        years.sort();
        let root = years.pop()?;
        let trees = ["texmf-config", "texmf-var", "texmf-dist"].map(|t| root.join(t));
        Some(TexLive::from_trees(&trees))
    }

    pub fn from_trees(trees: &[PathBuf]) -> TexLive {
        let mut files: HashMap<String, Vec<(String, PathBuf)>> = HashMap::new();
        for tree in trees {
            let Ok(listing) = std::fs::read_to_string(tree.join("ls-R")) else { continue };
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
                files.entry(line.to_string()).or_default().push((relative.clone(), tree.join(&relative)));
            }
        }
        TexLive { files }
    }

    pub fn find(&self, name: &str, kind: SearchKind) -> Option<&Path> {
        let base = name.rsplit('/').next().unwrap_or(name);
        let candidates = self.files.get(base)?;
        let suffix = if name.contains('/') { format!("/{name}") } else { String::new() };
        kind.subtrees().iter().find_map(|subtree| {
            candidates
                .iter()
                .find(|(relative, _)| relative.starts_with(subtree) && relative.ends_with(&suffix))
                .map(|(_, path)| path.as_path())
        })
    }

    pub fn read(&self, name: &str, kind: SearchKind) -> Option<Vec<u8>> {
        std::fs::read(self.find(name, kind)?).ok()
    }
}
