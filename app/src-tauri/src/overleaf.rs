use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};

const SITE: &str = "https://www.overleaf.com";
const LOGIN_WINDOW: &str = "overleaf-login";

fn keychain() -> keyring::Entry {
    keyring::Entry::new("app.uberleaf", "overleaf-session").expect("keychain entry name is valid")
}

fn stored_cookies() -> Option<String> {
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

fn client() -> Result<reqwest::Client, String> {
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
    parse_projects(&get("/project").await?.text().await.map_err(|e| e.to_string())?)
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
