#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod log;
mod overleaf;
mod realtime;
mod session;
mod sync;

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

use session::Session;
use tauri::Manager;
use uberleaf_tex::texlive::TexLive;

enum Job {
    Typeset { source: String, reply: mpsc::Sender<Result<Vec<u8>, String>> },
    Load(overleaf::Files),
    Update(String, Vec<u8>),
}

struct Engine(mpsc::Sender<Job>);

/// The format depends on the engine build, so its cache name carries the version.
fn format_path(cache: &PathBuf) -> PathBuf {
    cache.join(format!("pdflatex-{}.fmt", env!("CARGO_PKG_VERSION")))
}

fn load_or_build_format(cache: &PathBuf, texlive: &Option<Arc<TexLive>>) -> Result<Vec<u8>, String> {
    let path = format_path(cache);
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(bytes);
    }
    let bytes = session::build_format(texlive)?;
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
    })
    .to_string();
    let mut bytes = (header.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&output.pdf);
    bytes
}

fn start_engine(cache: PathBuf, sync_map: sync::SyncMap) -> mpsc::Sender<Job> {
    let (sender, jobs) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("typesetter".into())
        .stack_size(256 << 20)
        .spawn(move || {
            let texlive = TexLive::discover().map(Arc::new);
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
                let Some(Job::Typeset { source, reply }) = job else { continue };
                if session.is_none() {
                    match load_or_build_format(&cache, &texlive) {
                        Ok(format) => {
                            let mut fresh = Session::new(texlive.clone(), format);
                            fresh.load(project.clone());
                            session = Some(fresh);
                        }
                        Err(e) => {
                            let _ = reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let result = session.as_mut().unwrap().typeset(source.into_bytes()).map(|o| {
                    sync_map.replace(o.sync.clone());
                    encode(&o)
                });
                let _ = reply.send(result);
            }
        })
        .expect("cannot start the typesetter thread");
    sender
}

#[tauri::command]
async fn typeset(source: String, engine: tauri::State<'_, Engine>) -> Result<tauri::ipc::Response, String> {
    let (reply, result) = mpsc::channel();
    engine.0.send(Job::Typeset { source, reply }).map_err(|e| e.to_string())?;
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
    engine.0.send(Job::Load(download.files)).map_err(|e| e.to_string())?;
    Ok(OpenedProject { root: download.root, files })
}

/// Replaces a file the root document reads, such as an `\input` chapter or a `.bib`.
#[tauri::command]
fn update_file(path: String, text: String, engine: tauri::State<'_, Engine>) -> Result<(), String> {
    engine.0.send(Job::Update(path, text.into_bytes())).map_err(|e| e.to_string())
}

#[tauri::command]
fn close_project(engine: tauri::State<'_, Engine>) -> Result<(), String> {
    engine.0.send(Job::Load(overleaf::Files::new())).map_err(|e| e.to_string())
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
    engine.0.send(Job::Update(path, bytes)).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .manage(realtime::Realtime::default())
        .setup(|app| {
            let cache = app.path().app_cache_dir()?;
            let sync_map = sync::SyncMap::default();
            app.manage(Engine(start_engine(cache, sync_map.clone())));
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
