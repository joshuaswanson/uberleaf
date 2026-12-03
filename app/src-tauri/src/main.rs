#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod session;

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

use session::Session;
use tauri::Manager;
use uberleaf_tex::texlive::TexLive;

struct Job {
    source: String,
    reply: mpsc::Sender<Result<Vec<u8>, String>>,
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
    })
    .to_string();
    let mut bytes = (header.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&output.pdf);
    bytes
}

fn start_engine(cache: PathBuf) -> mpsc::Sender<Job> {
    let (sender, jobs) = mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("typesetter".into())
        .stack_size(256 << 20)
        .spawn(move || {
            let texlive = TexLive::discover().map(Arc::new);
            let mut session = None;
            while let Ok(mut job) = jobs.recv() {
                while let Ok(newer) = jobs.try_recv() {
                    let _ = job.reply.send(Err("superseded".into()));
                    job = newer;
                }
                if session.is_none() {
                    match load_or_build_format(&cache, &texlive) {
                        Ok(format) => session = Some(Session::new(texlive.clone(), format)),
                        Err(e) => {
                            let _ = job.reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let result = session.as_mut().unwrap().typeset(job.source.into_bytes()).map(|o| encode(&o));
                let _ = job.reply.send(result);
            }
        })
        .expect("cannot start the typesetter thread");
    sender
}

#[tauri::command]
async fn typeset(source: String, engine: tauri::State<'_, Engine>) -> Result<tauri::ipc::Response, String> {
    let (reply, result) = mpsc::channel();
    engine.0.send(Job { source, reply }).map_err(|e| e.to_string())?;
    let bytes = tauri::async_runtime::spawn_blocking(move || result.recv())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let cache = app.path().app_cache_dir()?;
            app.manage(Engine(start_engine(cache)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![typeset])
        .run(tauri::generate_context!())
        .expect("error while running uberleaf");
}
