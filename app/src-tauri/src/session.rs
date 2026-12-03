//! A typesetting session: the engine state for one document, its page
//! snapshots, and incremental re-typesetting after edits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uberleaf_tex::pdftex::Tex;
use uberleaf_tex::pdftex_ext::PageHook;
use uberleaf_tex::runtime::{Cancelled as Stopped, Runtime, Vfs};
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
    shown: Instant,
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
            shown: Instant::now(),
        }
    }

    /// Swaps in a new version of a project file. The next `typeset` resumes from the last
    /// page shipped before the job first opened that file, or starts over if there is none.
    pub fn update_file(&mut self, path: &str, bytes: Arc<Vec<u8>>) {
        self.project.insert(path.to_string(), bytes);
        if self.tex.is_some() {
            let mut snapshots = self.snapshots.lock().unwrap();
            let before = snapshots.iter().take_while(|s| !s.has_opened(path)).count();
            if before > 0 {
                snapshots.truncate(before);
                return;
            }
        }
        self.tex = None;
        self.snapshots.lock().unwrap().clear();
        self.source.clear();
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
        for (name, bytes) in self.carried.iter().chain(&self.project) {
            vfs.files.insert(name.clone(), bytes.clone());
        }
        vfs.files.insert(MAIN.into(), Arc::new(source.to_vec()));
        Tex::new(Runtime::new(vfs, JOB_INPUT.as_bytes()))
    }

    /// Typesets `source`, handing `partial` the pages finished so far whenever a run takes
    /// long enough for that to help, and giving up at a page boundary once `cancelled` says so.
    pub fn typeset(&mut self, source: Vec<u8>, cancelled: Cancelled, partial: Partial) -> Result<Output, String> {
        let start = Instant::now();
        let edit_at = self.source.iter().zip(&source).take_while(|(a, b)| a == b).count();
        let resume_from = self.tex.as_ref().and_then(|_| {
            let snapshots = self.snapshots.lock().unwrap();
            snapshots.iter().rposition(|s| s.input_position(MAIN).is_some_and(|p| p as usize <= edit_at))
        });
        let (mut engine, resumed_after, fresh) = match (resume_from, self.tex.take()) {
            (Some(index), Some(mut engine)) => {
                let mut snapshots = self.snapshots.lock().unwrap();
                snapshots.truncate(index + 1);
                engine.restore(&snapshots[index]);
                drop(snapshots);
                engine.rt.terminal_output.clear();
                for (name, bytes) in &self.project {
                    engine.rt.vfs.files.insert(name.clone(), bytes.clone());
                }
                engine.rt.replace_input(MAIN, source.clone());
                let resumed_after = engine.totalpages;
                (engine, resumed_after, false)
            }
            _ => {
                self.snapshots.lock().unwrap().clear();
                let mut engine = self.fresh_engine(&source);
                engine.rt.ext.snapshots = Some(self.snapshots.clone());
                (engine, 0, true)
            }
        };
        engine.rt.ext.page_hook = Some(page_hook(start, self.shown, resumed_after, cancelled, partial));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if fresh {
                engine.run()
            } else {
                engine.resume()
            }
        }));
        engine.rt.ext.page_hook = None;
        if let Err(payload) = result {
            if payload.is::<Stopped>() {
                self.tex = Some(engine);
                self.source = source;
                return Err("superseded".into());
            }
            self.snapshots.lock().unwrap().clear();
            self.source.clear();
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "the engine stopped unexpectedly".into());
            return Err(message);
        }
        let files = &engine.rt.vfs.files;
        for (name, bytes) in files.iter().filter(|(name, _)| carries_over(name) && !self.project.contains_key(*name)) {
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
        self.shown = Instant::now();
        Ok(Output { pdf, pages, resumed_after, millis: start.elapsed().as_secs_f64() * 1000.0, errors, problems, sync })
    }
}

pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;
pub type Partial = Arc<dyn Fn(Output) + Send + Sync>;

/// A newer edit abandons a run only while the preview is fresher than this, so continuous
/// typing still shows a result at least this often.
const STALE_AFTER: Duration = Duration::from_millis(250);

/// Runs shorter than this never show partial results; longer ones show them at most this often.
const PARTIAL_AFTER: Duration = Duration::from_millis(200);
const PARTIAL_EVERY: Duration = Duration::from_millis(600);

/// Checks for cancellation at every page boundary and, on long runs, hands out the pages so far.
fn page_hook(start: Instant, shown: Instant, resumed_after: i32, cancelled: Cancelled, partial: Partial) -> PageHook {
    let last = Mutex::new(None::<Instant>);
    Arc::new(move |tex: &mut Tex| {
        let now = Instant::now();
        if cancelled() && shown.elapsed() < STALE_AFTER {
            return true;
        }
        let mut last = last.lock().unwrap();
        let due = now.duration_since(start) >= PARTIAL_AFTER && last.map_or(true, |t| now.duration_since(t) >= PARTIAL_EVERY);
        if due && tex.totalpages > resumed_after {
            if let Some(pdf) = tex.pages_so_far("main.pdf") {
                partial(Output {
                    pdf: Arc::new(pdf),
                    pages: tex.totalpages,
                    resumed_after,
                    millis: start.elapsed().as_secs_f64() * 1000.0,
                    errors: Vec::new(),
                    problems: Vec::new(),
                    sync: tex.sync_index(),
                });
            }
            *last = Some(Instant::now());
        }
        false
    })
}

#[cfg(test)]
/// The PDF without its creation time, modification time and the ID derived from them,
/// which differ between sessions.
pub(crate) fn undated(pdf: &[u8]) -> Vec<u8> {
    let mut out = pdf.to_vec();
    for (key, close) in [(&b"/CreationDate (D:"[..], b')'), (&b"/ModDate (D:"[..], b')'), (&b"/ID ["[..], b']')] {
        if let Some(at) = out.windows(key.len()).position(|w| w == key) {
            let end = at + key.len() + out[at + key.len()..].iter().position(|&b| b == close).unwrap();
            out[at + key.len()..end].fill(b'0');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_document(marker: &str) -> Vec<u8> {
        let paragraph = "Typesetting keeps going while the first pages are already on screen. ".repeat(40);
        let pages: String = (0..400).map(|i| format!("\\section{{Part {i}}}\n{paragraph}\n\\newpage\n")).collect();
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{marker}\n{pages}\\end{{document}}\n").into_bytes()
    }

    #[test]
    fn streams_partial_pages_and_gives_up_when_superseded_early() {
        let Some(texlive) = TexLive::discover().map(Arc::new) else { return };
        let texlive = Some(texlive);
        let mut session = Session::new(texlive.clone(), build_format(&texlive).unwrap());

        let partials = Arc::new(Mutex::new(Vec::new()));
        let sink = partials.clone();
        let never: Cancelled = Arc::new(|| false);
        let partial: Partial = Arc::new(move |output: Output| sink.lock().unwrap().push(output));
        let full = session.typeset(long_document("First."), never.clone(), partial).unwrap();
        let partials = partials.lock().unwrap();
        assert!(!partials.is_empty(), "a long run shows pages before it ends");
        for output in partials.iter() {
            assert!(output.pages < full.pages);
            assert!(output.pdf.starts_with(b"%PDF") && output.pdf.ends_with(b"%%EOF\n"));
        }

        let superseded: Cancelled = Arc::new(|| true);
        let quiet: Partial = Arc::new(|_| {});
        let started = Instant::now();
        let result = session.typeset(long_document("Second."), superseded, quiet.clone());
        assert_eq!(result.err().as_deref(), Some("superseded"));
        assert!(started.elapsed().as_secs_f64() * 1000.0 < full.millis);

        let last = session.typeset(long_document("Third."), never, quiet).unwrap();
        assert_eq!(last.pages, full.pages);
        assert!(last.errors.is_empty());
    }

    #[test]
    fn editing_an_input_file_resumes_before_it_and_matches_a_full_run() {
        let Some(texlive) = TexLive::discover().map(Arc::new) else { return };
        let texlive = Some(texlive);
        let format = build_format(&texlive).unwrap();
        let paragraph = "Earlier pages stay as they were while a later chapter changes. ".repeat(40);
        let pages: String = (0..4).map(|i| format!("\\section{{Part {i}}}\n{paragraph}\n\\newpage\n")).collect();
        let main = format!("\\documentclass{{article}}\n\\begin{{document}}\n{pages}\\input{{sections/late}}\n\\end{{document}}\n").into_bytes();
        let chapter = |text: &str| Arc::new(format!("\\section{{Late}}\n{text}\n").into_bytes());
        let never: Cancelled = Arc::new(|| false);
        let quiet: Partial = Arc::new(|_| {});

        let mut session = Session::new(texlive.clone(), format.clone());
        session.load(HashMap::from([("sections/late.tex".to_string(), chapter("Before the edit."))]));
        session.typeset(main.clone(), never.clone(), quiet.clone()).unwrap();
        session.update_file("sections/late.tex", chapter("After the edit, with more words."));
        let resumed = session.typeset(main.clone(), never.clone(), quiet.clone()).unwrap();
        assert!(resumed.resumed_after >= 3, "resumed after {} pages", resumed.resumed_after);

        let mut fresh = Session::new(texlive, format);
        fresh.load(HashMap::from([("sections/late.tex".to_string(), chapter("After the edit, with more words."))]));
        let full = fresh.typeset(main, never, quiet).unwrap();
        assert_eq!(resumed.pages, full.pages);
        assert!(undated(&resumed.pdf) == undated(&full.pdf), "the resumed PDF differs from a full run");
    }

    #[test]
    fn edits_to_a_file_read_on_the_first_page_show_up() {
        let Some(texlive) = TexLive::discover().map(Arc::new) else { return };
        let texlive = Some(texlive);
        let format = build_format(&texlive).unwrap();
        let main = b"\\documentclass{article}\n\\begin{document}\n\\begin{abstract}\n\\input{sections/abstract}\n\\end{abstract}\nBody.\n\\end{document}\n".to_vec();
        let abstract_text = |text: &str| Arc::new(text.as_bytes().to_vec());
        let never: Cancelled = Arc::new(|| false);
        let quiet: Partial = Arc::new(|_| {});

        let mut session = Session::new(texlive.clone(), format.clone());
        session.load(HashMap::from([("sections/abstract.tex".to_string(), abstract_text("First version."))]));
        session.typeset(main.clone(), never.clone(), quiet.clone()).unwrap();
        for version in ["Second version.", "Third version, longer than the others."] {
            session.update_file("sections/abstract.tex", abstract_text(version));
            let edited = session.typeset(main.clone(), never.clone(), quiet.clone()).unwrap();
            let mut fresh = Session::new(texlive.clone(), format.clone());
            fresh.load(HashMap::from([("sections/abstract.tex".to_string(), abstract_text(version))]));
            let full = fresh.typeset(main.clone(), never.clone(), quiet.clone()).unwrap();
            assert!(undated(&edited.pdf) == undated(&full.pdf), "the PDF still shows an older abstract after editing to {version:?}");
        }
    }
}
