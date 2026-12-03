use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};

const SITE: &str = "https://www.overleaf.com";
const LOGIN_WINDOW: &str = "overleaf-login";

fn keychain() -> keyring::Entry {
    keyring::Entry::new("app.uberleaf", "overleaf-session").expect("keychain entry name is valid")
}

pub(crate) fn stored_cookies() -> Option<String> {
    keychain().get_password().ok()
}

fn forget_cookies() {
    let _ = keychain().delete_credential();
}

/// Reads every overleaf.com cookie from the login webview, HTTP-only ones included,
/// and keeps them in the Keychain as a ready-made Cookie header.
fn capture_session(app: &AppHandle) -> Result<(), String> {
    let window = app.get_webview_window(LOGIN_WINDOW).ok_or("login window closed")?;
    let cookies: Vec<_> = window
        .cookies()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|c| c.domain().is_some_and(|d| d.trim_start_matches('.').ends_with("overleaf.com")))
        .collect();
    let header = cookies
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ");
    keychain().set_password(&header).map_err(|e| e.to_string())?;
    let _ = window.close();
    Ok(())
}

#[tauri::command]
pub async fn overleaf_login(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(LOGIN_WINDOW) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let handle = app.clone();
    WebviewWindowBuilder::new(
        &app,
        LOGIN_WINDOW,
        WebviewUrl::External(Url::parse(&format!("{SITE}/login")).unwrap()),
    )
    .title("Log in to Overleaf")
    .inner_size(480.0, 720.0)
    .on_navigation(move |url| {
        if url.host_str() == Some("www.overleaf.com") && url.path() == "/project" {
            let app = handle.clone();
            // Cookie reads wait on the main thread, which is running this callback.
            std::thread::spawn(move || {
                let outcome = capture_session(&app);
                let _ = app.emit("overleaf-login", outcome.err());
            });
        }
        true
    })
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn overleaf_logout() {
    forget_cookies();
    *SESSION.lock().unwrap() = None;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    id: String,
    name: String,
    owner: String,
    last_updated: String,
    access_level: String,
    archived: bool,
    trashed: bool,
}

fn unescape_html(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn meta_content<'a>(html: &'a str, name: &str) -> Option<&'a str> {
    let tag_start = html.find(&format!("name=\"{name}\""))?;
    let tag = &html[html[..tag_start].rfind('<')?..];
    let tag = &tag[..tag.find('>')?];
    let value = &tag[tag.find("content=\"")? + "content=\"".len()..];
    Some(&value[..value.find('"')?])
}

fn parse_projects(html: &str) -> Result<Vec<Project>, String> {
    let blob = meta_content(html, "ol-prefetchedProjectsBlob").ok_or("Overleaf's project page changed shape")?;
    let json: serde_json::Value = serde_json::from_str(&unescape_html(blob)).map_err(|e| e.to_string())?;
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let projects = json["projects"].as_array().ok_or("Overleaf sent no project list")?;
    Ok(projects
        .iter()
        .map(|p| {
            let owner = &p["owner"];
            let owner_name = format!("{} {}", text(&owner["firstName"]), text(&owner["lastName"]));
            Project {
                id: text(&p["id"]),
                name: text(&p["name"]),
                owner: if owner_name.trim().is_empty() { text(&owner["email"]) } else { owner_name.trim().to_string() },
                last_updated: text(&p["lastUpdated"]),
                access_level: text(&p["accessLevel"]),
                archived: p["archived"].as_bool().unwrap_or(false),
                trashed: p["trashed"].as_bool().unwrap_or(false),
            }
        })
        .collect())
}

pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("uberleaf/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// Fetches a page or file with the stored session, failing with "logged-out" when Overleaf
/// sends the request to its login page.
async fn get(path: &str) -> Result<reqwest::Response, String> {
    let cookies = stored_cookies().ok_or("logged-out")?;
    let response = client()?
        .get(format!("{SITE}{path}"))
        .header(reqwest::header::COOKIE, cookies)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status().is_redirection() {
        forget_cookies();
        return Err("logged-out".into());
    }
    if !response.status().is_success() {
        return Err(format!("Overleaf answered {}", response.status()));
    }
    Ok(response)
}

pub type Files = HashMap<String, Arc<Vec<u8>>>;

/// The document LaTeX starts from: `main.tex` when it is one, otherwise the shallowest
/// `.tex` file that declares a document class.
fn root_document(files: &Files) -> Option<String> {
    let declares_class = |name: &String| {
        name.ends_with(".tex") && String::from_utf8_lossy(&files[name]).contains("\\documentclass")
    };
    if files.contains_key("main.tex") && declares_class(&"main.tex".to_string()) {
        return Some("main.tex".into());
    }
    let mut candidates: Vec<&String> = files.keys().filter(|n| declares_class(n)).collect();
    candidates.sort_by_key(|n| (n.matches('/').count(), n.len(), n.as_str()));
    candidates.first().map(|n| n.to_string())
}

fn unzip(bytes: &[u8]) -> Result<Files, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut files = Files::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name().and_then(|p| p.to_str().map(str::to_string)) else { continue };
        let mut data = Vec::with_capacity(entry.size() as usize);
        std::io::Read::read_to_end(&mut entry, &mut data).map_err(|e| e.to_string())?;
        files.insert(name, Arc::new(data));
    }
    Ok(files)
}

pub struct Download {
    pub root: String,
    pub files: Files,
}

pub async fn download_project(id: &str) -> Result<Download, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("not an Overleaf project id".into());
    }
    let bytes = get(&format!("/project/{id}/download/zip")).await?.bytes().await.map_err(|e| e.to_string())?;
    let files = unzip(&bytes)?;
    let root = root_document(&files).ok_or("this project has no .tex file with a \\documentclass")?;
    Ok(Download { root, files })
}

/// Lists the account's projects, or fails with "logged-out" when there is no usable session.
#[tauri::command]
pub async fn overleaf_projects() -> Result<Vec<Project>, String> {
    let page = get("/project").await?.text().await.map_err(|e| e.to_string())?;
    remember_session_details(&page);
    parse_projects(&page)
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetails {
    csrf_token: String,
    user_id: String,
}

static SESSION: std::sync::Mutex<Option<SessionDetails>> = std::sync::Mutex::new(None);

fn remember_session_details(page: &str) -> Option<SessionDetails> {
    let details = SessionDetails {
        csrf_token: unescape_html(meta_content(page, "ol-csrfToken")?),
        user_id: unescape_html(meta_content(page, "ol-user_id").unwrap_or_default()),
    };
    *SESSION.lock().unwrap() = Some(details.clone());
    Some(details)
}

/// The CSRF token Overleaf expects on every change, and the signed-in user's id.
async fn session_details() -> Result<SessionDetails, String> {
    if let Some(details) = SESSION.lock().unwrap().clone() {
        return Ok(details);
    }
    let page = get("/project").await?.text().await.map_err(|e| e.to_string())?;
    remember_session_details(&page).ok_or_else(|| "Overleaf's page has no CSRF token".into())
}

#[tauri::command]
pub async fn overleaf_session() -> Result<SessionDetails, String> {
    session_details().await
}

/// Only project-scoped endpoints, so the page can't reach account settings through this.
fn allowed_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/project/") else { return false };
    let id = rest.split(['/', '?']).next().unwrap_or("");
    id.len() == 24 && id.chars().all(|c| c.is_ascii_hexdigit()) && !path.contains("..") && !path.contains("//")
}

async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    let cookies = stored_cookies().ok_or("logged-out")?;
    let details = session_details().await?;
    let response = request
        .header(reqwest::header::COOKIE, cookies)
        .header("X-Csrf-Token", details.csrf_token)
        .header(reqwest::header::ORIGIN, SITE)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status().is_redirection() {
        return Err("logged-out".into());
    }
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let message = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v["message"].as_str().or(v["error"].as_str()).map(str::to_string))
            .unwrap_or_else(|| format!("Overleaf answered {status}"));
        return Err(message);
    }
    Ok(response)
}

/// Calls one of a project's JSON endpoints (file tree changes, history) with the session and CSRF token.
#[tauri::command]
pub async fn overleaf_request(
    method: String,
    path: String,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    if !allowed_path(&path) {
        return Err("that Overleaf address isn't allowed".into());
    }
    let client = client()?;
    let url = format!("{SITE}{path}");
    let request = match method.as_str() {
        "GET" => client.get(url),
        "POST" => client.post(url).json(&body.unwrap_or_else(|| serde_json::json!({}))),
        "DELETE" => client.delete(url),
        _ => return Err("unsupported method".into()),
    };
    let text = send(request).await?.text().await.map_err(|e| e.to_string())?;
    Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
}

/// Uploads a file into a project folder, as Overleaf's own uploader does.
#[tauri::command]
pub async fn overleaf_upload(
    project_id: String,
    folder_id: String,
    name: String,
    data: Vec<u8>,
) -> Result<serde_json::Value, String> {
    let path = format!("/project/{project_id}/upload");
    if !allowed_path(&path) || !folder_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("not an Overleaf project".into());
    }
    let part = reqwest::multipart::Part::bytes(data).file_name(name.clone());
    let form = reqwest::multipart::Form::new()
        .text("name", name)
        .text("type", "application/octet-stream")
        .part("qqfile", part);
    let request = client()?.post(format!("{SITE}{path}?folder_id={folder_id}")).multipart(form);
    let text = send(request).await?.text().await.map_err(|e| e.to_string())?;
    Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
}

/// Downloads a binary project file, such as a figure a collaborator just added.
pub async fn fetch_file(project_id: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let path = format!("/project/{project_id}/file/{file_id}");
    if !allowed_path(&path) || !file_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("not an Overleaf file".into());
    }
    Ok(get(&path).await?.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_projects_from_the_page_meta_tag() {
        let html = r#"<meta name="ol-csrfToken" content="x"><meta name="ol-prefetchedProjectsBlob" data-type="json" content="{&quot;totalSize&quot;:1,&quot;projects&quot;:[{&quot;id&quot;:&quot;abc&quot;,&quot;name&quot;:&quot;Thesis &amp; notes&quot;,&quot;archived&quot;:false,&quot;trashed&quot;:false,&quot;accessLevel&quot;:&quot;owner&quot;,&quot;lastUpdated&quot;:&quot;2026-11-30T10:00:00.000Z&quot;,&quot;owner&quot;:{&quot;id&quot;:&quot;u&quot;,&quot;email&quot;:&quot;a@b.c&quot;,&quot;firstName&quot;:&quot;Ada&quot;,&quot;lastName&quot;:&quot;L&quot;}}]}">"#;
        let projects = parse_projects(html).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Thesis & notes");
        assert_eq!(projects[0].owner, "Ada L");
    }

    #[test]
    fn only_project_paths_are_allowed() {
        assert!(allowed_path("/project/6b0f4c3f67f49ac558f2c147/updates?min_count=10"));
        assert!(allowed_path("/project/6b0f4c3f67f49ac558f2c147/doc/6b0f4c3f67f49ac558f2c148/rename"));
        assert!(allowed_path("/project/6b0f4c3f67f49ac558f2c147?x=1"));
        assert!(!allowed_path("/user/settings"));
        assert!(!allowed_path("/project/6b0f4c3f67f49ac558f2c147/../../user/delete"));
        assert!(!allowed_path("/project/abc/updates"));
    }

    #[test]
    fn reads_the_csrf_token_and_user() {
        let page = r#"<meta name="ol-csrfToken" content="tok&amp;en"><meta name="ol-user_id" content="u1">"#;
        let details = remember_session_details(page).unwrap();
        assert_eq!(details.csrf_token, "tok&en");
        assert_eq!(details.user_id, "u1");
    }

    #[test]
    fn picks_the_document_that_declares_a_class() {
        let file = |s: &str| Arc::new(s.as_bytes().to_vec());
        let mut files = Files::new();
        files.insert("chapters/intro.tex".into(), file("\\section{Intro}"));
        files.insert("thesis.tex".into(), file("\\documentclass{book}"));
        files.insert("old/draft.tex".into(), file("\\documentclass{article}"));
        assert_eq!(root_document(&files).as_deref(), Some("thesis.tex"));
        files.insert("main.tex".into(), file("\\documentclass{article}"));
        assert_eq!(root_document(&files).as_deref(), Some("main.tex"));
    }
}
