#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod log;
mod export;
mod overleaf;
mod realtime;
mod session;
mod sync;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use session::Session;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Emitter, Manager};
use uberleaf_tex::texlive::TexLive;

enum Job {
    Typeset { source: String, generation: u64, pages: Channel, reply: mpsc::Sender<Result<Vec<u8>, String>> },
    Load(overleaf::Files),
    Update(String, Vec<u8>),
}

struct Engine {
    jobs: mpsc::Sender<Job>,
    generation: Arc<AtomicU64>,
}

/// The format depends on the engine build and on where its files came from.
fn format_path(cache: &PathBuf, texlive: &TexLive) -> PathBuf {
    let source = if texlive.is_local() { "local" } else { "tl2023" };
    cache.join(format!("pdflatex-{}-{source}.fmt", env!("CARGO_PKG_VERSION")))
}

fn load_or_build_format(cache: &PathBuf, texlive: &Arc<TexLive>) -> Result<Vec<u8>, String> {
    let path = format_path(cache, texlive);
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(bytes);
    }
    texlive.prefetch_format();
    let bytes = session::build_format(&Some(texlive.clone()))?;
    let _ = std::fs::create_dir_all(cache);
    let _ = std::fs::write(&path, &bytes);
    Ok(bytes)
}

/// Encodes a typesetting result as a JSON header, its length first, then the PDF.
fn encode(output: &session::Output) -> Vec<u8> {
    let header = serde_json::json!({
        "pages": output.pages,
        "resumedAfter": output.resumed_after,
        "millis": output.millis,
        "errors": output.errors,
        "problems": output.problems,
        "prints": output.prints.iter().map(|p| format!("{p:016x}")).collect::<Vec<_>>(),
    })
    .to_string();
    let mut bytes = (header.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&output.pdf);
    bytes
}

/// Tells the window what the package downloader is doing, for the status line.
fn package_listener(app: tauri::AppHandle) -> uberleaf_tex::packages::FetchListener {
    use uberleaf_tex::packages::FetchEvent;
    Arc::new(move |event| {
        let message = match event {
            FetchEvent::Downloading(package) => format!("Downloading {package}…"),
            FetchEvent::Installed(_) => return,
            FetchEvent::Failed(package, error) => format!("Could not download {package}: {error}"),
        };
        let _ = app.emit("typesetter-status", message);
    })
}

fn start_engine(listener: uberleaf_tex::packages::FetchListener, cache: PathBuf, generation: Arc<AtomicU64>, last_pdf: export::LastPdf, sync_map: sync::SyncMap) -> mpsc::Sender<Job> {
    let (sender, jobs) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("typesetter".into())
        .stack_size(256 << 20)
        .spawn(move || {
            let use_local = std::env::var_os("UBERLEAF_NO_LOCAL_TEXLIVE").is_none();
            let texlive = Arc::new(TexLive::with_downloads(cache.clone(), use_local, listener));
            let mut session: Option<Session> = None;
            let mut project = overleaf::Files::new();
            while let Ok(first) = jobs.recv() {
                let mut job: Option<Job> = None;
                for next in std::iter::once(first).chain(jobs.try_iter()) {
                    match next {
                        Job::Load(files) => {
                            if let Some(session) = session.as_mut() {
                                session.load(files.clone());
                            }
                            project = files;
                        }
                        Job::Update(path, bytes) => {
                            let bytes = Arc::new(bytes);
                            if let Some(session) = session.as_mut() {
                                session.update_file(&path, bytes.clone());
                            }
                            project.insert(path, bytes);
                        }
                        typeset => {
                            if let Some(Job::Typeset { reply, .. }) = job.replace(typeset) {
                                let _ = reply.send(Err("superseded".into()));
                            }
                        }
                    }
                }
                let Some(Job::Typeset { source, generation: mine, pages, reply }) = job else { continue };
                if session.is_none() {
                    match load_or_build_format(&cache, &texlive) {
                        Ok(format) => {
                            let mut fresh = Session::new(Some(texlive.clone()), format);
                            fresh.load(project.clone());
                            session = Some(fresh);
                        }
                        Err(e) => {
                            let _ = reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let current = generation.clone();
                let cancelled: session::Cancelled = Arc::new(move || current.load(Ordering::Relaxed) != mine);
                let partial: session::Partial = Arc::new(move |output| {
                    let _ = pages.send(InvokeResponseBody::Raw(encode(&output)));
                });
                let result = session.as_mut().unwrap().typeset(source.into_bytes(), cancelled, partial).map(|output| {
                    last_pdf.set(output.pdf.clone());
                    sync_map.replace(output.sync.clone());
                    encode(&output)
                });
                let _ = reply.send(result);
            }
        })
        .expect("cannot start the typesetter thread");
    sender
}

#[tauri::command]
async fn typeset(source: String, pages: Channel, engine: tauri::State<'_, Engine>) -> Result<tauri::ipc::Response, String> {
    let (reply, result) = mpsc::channel();
    let generation = engine.generation.fetch_add(1, Ordering::Relaxed) + 1;
    engine.jobs.send(Job::Typeset { source, generation, pages, reply }).map_err(|e| e.to_string())?;
    let bytes = tauri::async_runtime::spawn_blocking(move || result.recv())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[derive(serde::Serialize)]
struct ProjectFile {
    path: String,
    text: Option<String>,
}

#[derive(serde::Serialize)]
struct OpenedProject {
    root: String,
    files: Vec<ProjectFile>,
}

fn is_text(path: &str) -> bool {
    const TEXT: &[&str] = &["tex", "bib", "sty", "cls", "bst", "bbx", "cbx", "def", "cfg", "clo", "txt", "md", "ltx", "dtx", "ins", "tikz", "csv", "dat"];
    path.rsplit_once('.').is_some_and(|(_, ext)| TEXT.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Downloads a project, hands its files to the typesetter, and returns the root document.
#[tauri::command]
async fn open_project(id: String, engine: tauri::State<'_, Engine>) -> Result<OpenedProject, String> {
    let download = overleaf::download_project(&id).await?;
    let mut files: Vec<ProjectFile> = download
        .files
        .iter()
        .map(|(path, bytes)| ProjectFile {
            path: path.clone(),
            text: is_text(path).then(|| String::from_utf8_lossy(bytes).into_owned()),
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    engine.jobs.send(Job::Load(download.files)).map_err(|e| e.to_string())?;
    Ok(OpenedProject { root: download.root, files })
}

/// Replaces a file the root document reads, such as an `\input` chapter or a `.bib`.
#[tauri::command]
fn update_file(path: String, text: String, engine: tauri::State<'_, Engine>) -> Result<(), String> {
    engine.jobs.send(Job::Update(path, text.into_bytes())).map_err(|e| e.to_string())
}

#[tauri::command]
fn close_project(engine: tauri::State<'_, Engine>) -> Result<(), String> {
    engine.jobs.send(Job::Load(overleaf::Files::new())).map_err(|e| e.to_string())
}

/// Downloads a binary file from a project, like a newly uploaded figure, and hands it to the typesetter.
#[tauri::command]
async fn fetch_project_file(
    project_id: String,
    file_id: String,
    path: String,
    engine: tauri::State<'_, Engine>,
) -> Result<(), String> {
    let bytes = overleaf::fetch_file(&project_id, &file_id).await?;
    engine.jobs.send(Job::Update(path, bytes)).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .manage(realtime::Realtime::default())
        .setup(|app| {
            let cache = app.path().app_cache_dir()?;
            let generation = Arc::new(AtomicU64::new(0));
            let last_pdf = export::LastPdf::default();
            let sync_map = sync::SyncMap::default();
            let jobs = start_engine(package_listener(app.handle().clone()), cache, generation.clone(), last_pdf.clone(), sync_map.clone());
            app.manage(Engine { jobs, generation });
            app.manage(last_pdf);
            app.manage(sync_map);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sync::sync_to_source,
            sync::sync_to_pdf,
            typeset,
            open_project,
            close_project,
            update_file,
            fetch_project_file,
            export::export_pdf,
            export::drag_pdf,
            overleaf::overleaf_login,
            overleaf::overleaf_logout,
            overleaf::overleaf_projects,
            overleaf::overleaf_session,
            overleaf::overleaf_request,
            overleaf::overleaf_upload,
            realtime::realtime_connect,
            realtime::realtime_disconnect,
            realtime::realtime_emit
        ])
        .run(tauri::generate_context!())
        .expect("error while running uberleaf");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf_of(reply: Result<Vec<u8>, String>) -> Vec<u8> {
        let bytes = reply.expect("typesetting failed");
        let header = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        bytes[4 + header..].to_vec()
    }

    /// Sends what the window sends while someone types in an included file: an update of
    /// the file, then a typeset request, once per keystroke and faster than a run takes.
    #[test]
    fn typing_in_an_included_file_keeps_the_preview_current() {
        if TexLive::discover().is_none() {
            return;
        }
        let cache = std::env::temp_dir().join(format!("uberleaf-typing-{}", std::process::id()));
        let generation = Arc::new(AtomicU64::new(0));
        let jobs = start_engine(Arc::new(|_| {}), cache.clone(), generation.clone(), export::LastPdf::default(), sync::SyncMap::default());
        let typeset = |source: &str| {
            let (reply, result) = mpsc::channel();
            let mine = generation.fetch_add(1, Ordering::Relaxed) + 1;
            let pages = Channel::new(|_| Ok(()));
            jobs.send(Job::Typeset { source: source.into(), generation: mine, pages, reply }).unwrap();
            result
        };
        let paragraph = "Body text that fills the pages after the abstract. ".repeat(60);
        let body: String = (0..6).map(|i| format!("\\section{{Part {i}}}\n{paragraph}\n")).collect();
        let main = format!("\\documentclass[twocolumn]{{article}}\n\\begin{{document}}\n\\begin{{abstract}}\n\\input{{sections/abstract}}\n\\end{{abstract}}\n{body}\\end{{document}}\n");
        let files = overleaf::Files::from([("sections/abstract.tex".to_string(), Arc::new(b"Covert channels.".to_vec()))]);
        jobs.send(Job::Load(files.clone())).unwrap();
        pdf_of(typeset(&main).recv().unwrap());

        let typed = "Covert channels permit communication between co-resident processes through shared resources not intended for that purpose.";
        let mut replies = Vec::new();
        for end in "Covert channels.".len() - 1..=typed.len() {
            let text = typed[..end].to_string();
            jobs.send(Job::Update("sections/abstract.tex".into(), text.into_bytes())).unwrap();
            replies.push(typeset(&main));
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        let results: Vec<_> = replies.into_iter().map(|r| r.recv().unwrap()).collect();
        let shown = results.iter().filter(|r| r.is_ok()).count();
        let last = pdf_of(results.into_iter().last().unwrap());

        let format = load_or_build_format(&cache, &Arc::new(TexLive::discover().unwrap())).unwrap();
        let mut fresh = Session::new(TexLive::discover().map(Arc::new), format);
        let mut final_files = files;
        final_files.insert("sections/abstract.tex".into(), Arc::new(typed.as_bytes().to_vec()));
        fresh.load(final_files);
        let never: session::Cancelled = Arc::new(|| false);
        let expected = fresh.typeset(main.into_bytes(), never, Arc::new(|_| {})).unwrap();
        let _ = std::fs::remove_dir_all(&cache);

        assert!(session::undated(&last) == session::undated(&expected.pdf), "the preview after typing does not show the typed abstract");
        assert!(shown >= 8, "only {shown} previews came back while typing");
    }

    /// Holding down a key sends a keystroke about every 33 ms, faster than a run finishes;
    /// the page being edited must still come back for most of them.
    #[test]
    fn holding_down_a_key_keeps_showing_the_edited_page() {
        if TexLive::discover().is_none() {
            return;
        }
        let cache = std::env::temp_dir().join(format!("uberleaf-holding-{}", std::process::id()));
        let generation = Arc::new(AtomicU64::new(0));
        let jobs = start_engine(Arc::new(|_| {}), cache.clone(), generation.clone(), export::LastPdf::default(), sync::SyncMap::default());
        let shown = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let typeset = |source: &str| {
            let (reply, result) = mpsc::channel();
            let mine = generation.fetch_add(1, Ordering::Relaxed) + 1;
            let counter = shown.clone();
            let pages = Channel::new(move |_| {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(())
            });
            jobs.send(Job::Typeset { source: source.into(), generation: mine, pages, reply }).unwrap();
            result
        };
        let paragraph = "Body text that fills the pages after the abstract. ".repeat(60);
        let body: String = (0..6).map(|i| format!("\\section{{Part {i}}}\n{paragraph}\n")).collect();
        let main = format!("\\documentclass[twocolumn]{{article}}\n\\usepackage{{hyperref}}\n\\usepackage{{microtype}}\n\\begin{{document}}\n\\begin{{abstract}}\n\\input{{sections/abstract}}\n\\end{{abstract}}\n{body}\\end{{document}}\n");
        jobs.send(Job::Load(overleaf::Files::from([("sections/abstract.tex".to_string(), Arc::new(b"Covert".to_vec()))]))).unwrap();
        pdf_of(typeset(&main).recv().unwrap());

        let held = 60;
        let before = shown.load(Ordering::Relaxed);
        let mut replies = Vec::new();
        for n in 1..=held {
            jobs.send(Job::Update("sections/abstract.tex".into(), format!("Covert{}", "s".repeat(n)).into_bytes())).unwrap();
            replies.push(typeset(&main));
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
        let finished = replies.into_iter().map(|r| r.recv().unwrap()).filter(|r| r.is_ok()).count();
        let updates = shown.load(Ordering::Relaxed) - before + finished;
        let _ = std::fs::remove_dir_all(&cache);
        assert!(updates >= held / 3, "only {updates} preview updates during {held} held keystrokes");
    }
}
