//! A typesetting session: the engine state for one document, its page
//! snapshots, and incremental re-typesetting after edits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use uberleaf_tex::pdftex::Tex;
use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::snapshot::SnapshotSink;
use uberleaf_tex::texlive::TexLive;

pub const MAIN: &str = "main.tex";
const JOB_INPUT: &str = "&pdflatex \\nonstopmode\\input main\n";
const POOL: &[u8] = include_bytes!("../../../engine/pdftex.pool");

/// Files the engine reads that a run leaves behind for the next one, like `.aux`.
fn carries_over(name: &str) -> bool {
    !matches!(name, "TEX.POOL" | "pdflatex.fmt" | MAIN | "main.pdf" | "main.log")
}

pub struct Output {
    pub pdf: Arc<Vec<u8>>,
    pub pages: i32,
    pub resumed_after: i32,
    pub millis: f64,
    pub errors: Vec<String>,
    pub sync: uberleaf_tex::synctex::SyncIndex,
    pub problems: Vec<crate::log::Problem>,
}

pub struct Session {
    texlive: Option<Arc<TexLive>>,
    format: Arc<Vec<u8>>,
    tex: Option<Tex>,
    snapshots: SnapshotSink,
    source: Vec<u8>,
    carried: HashMap<String, Arc<Vec<u8>>>,
    project: HashMap<String, Arc<Vec<u8>>>,
}

fn vfs(texlive: &Option<Arc<TexLive>>) -> Vfs {
    let mut vfs = Vfs::default();
    vfs.files.insert("TEX.POOL".into(), Arc::new(POOL.to_vec()));
    vfs.texlive = texlive.clone();
    vfs
}

/// Builds `pdflatex.fmt` with INITEX, as `fmtutil` would.
pub fn build_format(texlive: &Option<Arc<TexLive>>) -> Result<Vec<u8>, String> {
    let mut tex = Tex::new(Runtime::new(vfs(texlive), b"*pdflatex.ini\n"));
    tex.run();
    tex.rt.vfs.files.get("pdflatex.fmt").map(|f| f.to_vec()).ok_or_else(|| {
        let log = tex.rt.vfs.files.get("pdflatex.log").map(|l| String::from_utf8_lossy(l).into_owned());
        format!("building the LaTeX format failed\n{}", log.unwrap_or_default())
    })
}

fn errors_in_log(log: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(log);
    let lines: Vec<&str> = text.lines().collect();
    let mut errors = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(message) = line.strip_prefix("! ") {
            let location = lines[i + 1..].iter().take(8).find(|l| l.starts_with("l.")).map(|l| {
                l.split_whitespace().next().unwrap_or("").trim_start_matches("l.").to_string()
            });
            errors.push(match location {
                Some(line_number) => format!("line {line_number}: {message}"),
                None => message.to_string(),
            });
        }
    }
    errors
}

impl Session {
    pub fn new(texlive: Option<Arc<TexLive>>, format: Vec<u8>) -> Session {
        Session {
            texlive,
            format: Arc::new(format),
            tex: None,
            snapshots: Arc::new(Mutex::new(Vec::new())),
            source: Vec::new(),
            carried: HashMap::new(),
            project: HashMap::new(),
        }
    }

    /// Swaps in a new version of a project file. Snapshots only track the root document,
    /// so the next `typeset` is a full run.
    pub fn update_file(&mut self, path: &str, bytes: Arc<Vec<u8>>) {
        self.tex = None;
        self.snapshots.lock().unwrap().clear();
        self.source.clear();
        self.project.insert(path.to_string(), bytes);
    }

    /// Starts over with another project's files; the next `typeset` is a full run.
    pub fn load(&mut self, project: HashMap<String, Arc<Vec<u8>>>) {
        self.tex = None;
        self.snapshots.lock().unwrap().clear();
        self.source.clear();
        self.carried.clear();
        self.project = project;
    }

    fn fresh_engine(&self, source: &[u8]) -> Tex {
        let mut vfs = vfs(&self.texlive);
        vfs.files.insert("pdflatex.fmt".into(), self.format.clone());
        for (name, bytes) in self.project.iter().chain(&self.carried) {
            vfs.files.insert(name.clone(), bytes.clone());
        }
        vfs.files.insert(MAIN.into(), Arc::new(source.to_vec()));
        Tex::new(Runtime::new(vfs, JOB_INPUT.as_bytes()))
    }

    pub fn typeset(&mut self, source: Vec<u8>) -> Result<Output, String> {
        let start = Instant::now();
        let edit_at = self.source.iter().zip(&source).take_while(|(a, b)| a == b).count();
        let mut tex = self.tex.take();
        let resume_from = tex.as_ref().and_then(|_| {
            let snapshots = self.snapshots.lock().unwrap();
            snapshots.iter().rposition(|s| s.input_position(MAIN).is_some_and(|p| p as usize <= edit_at))
        });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match (resume_from, tex.as_mut()) {
            (Some(index), Some(engine)) => {
                let mut snapshots = self.snapshots.lock().unwrap();
                snapshots.truncate(index + 1);
                engine.restore(&snapshots[index]);
                drop(snapshots);
                engine.rt.terminal_output.clear();
                engine.rt.replace_input(MAIN, source.clone());
                let resumed_after = engine.totalpages;
                engine.resume();
                resumed_after
            }
            _ => {
                self.snapshots.lock().unwrap().clear();
                let mut engine = self.fresh_engine(&source);
                engine.rt.ext.snapshots = Some(self.snapshots.clone());
                engine.run();
                tex = Some(engine);
                0
            }
        }));
        let resumed_after = match result {
            Ok(page) => page,
            Err(payload) => {
                self.snapshots.lock().unwrap().clear();
                self.source.clear();
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "the engine stopped unexpectedly".into());
                return Err(message);
            }
        };
        let engine = tex.unwrap();
        let files = &engine.rt.vfs.files;
        for (name, bytes) in files.iter().filter(|(name, _)| carries_over(name)) {
            self.carried.insert(name.clone(), bytes.clone());
        }
        let errors = files.get("main.log").map(|log| errors_in_log(log)).unwrap_or_default();
        let problems = files.get("main.log").map(|log| crate::log::problems_in_log(log)).unwrap_or_default();
        let pdf = files.get("main.pdf").cloned();
        let pages = engine.totalpages;
        let sync = engine.sync_index();
        self.tex = Some(engine);
        self.source = source;
        let pdf = pdf.ok_or_else(|| errors.first().cloned().unwrap_or_else(|| "no pages were produced".into()))?;
        Ok(Output { pdf, pages, resumed_after, millis: start.elapsed().as_secs_f64() * 1000.0, errors, problems, sync })
    }
}
