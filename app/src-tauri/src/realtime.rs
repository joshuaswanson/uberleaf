//! Overleaf's real-time service: a socket.io 0.9 connection to one project.
//! This side only carries events; the editor applies operations, so keystrokes
//! and remote edits are ordered in one place.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use crate::overleaf;

const HOST: &str = "www.overleaf.com";

#[derive(Debug, PartialEq)]
pub enum Frame {
    Disconnect,
    Connect,
    Heartbeat,
    Event { ack: Option<u64>, name: String, args: Vec<Value> },
    Ack { id: u64, args: Vec<Value> },
    Error(String),
    Other,
}

/// Parses `type:id:endpoint:data`, the socket.io 0.9 wire format.
pub fn parse_frame(raw: &str) -> Frame {
    let mut parts = raw.splitn(4, ':');
    let kind = parts.next().unwrap_or("");
    let id = parts.next().unwrap_or("");
    let _endpoint = parts.next();
    let data = parts.next().unwrap_or("");
    match kind {
        "0" => Frame::Disconnect,
        "1" => Frame::Connect,
        "2" => Frame::Heartbeat,
        "5" => {
            let Ok(event) = serde_json::from_str::<Value>(data) else { return Frame::Other };
            let ack = id.trim_end_matches('+').parse().ok();
            Frame::Event {
                ack,
                name: event["name"].as_str().unwrap_or_default().to_string(),
                args: event["args"].as_array().cloned().unwrap_or_default(),
            }
        }
        "6" => {
            let (number, rest) = data.split_once('+').unwrap_or((data, "[]"));
            match (number.parse(), serde_json::from_str::<Value>(rest)) {
                (Ok(id), Ok(Value::Array(args))) => Frame::Ack { id, args },
                _ => Frame::Other,
            }
        }
        "7" => Frame::Error(data.to_string()),
        _ => Frame::Other,
    }
}

pub fn event_frame(name: &str, args: &[Value], ack: Option<u64>) -> String {
    let body = json!({ "name": name, "args": args });
    match ack {
        Some(id) => format!("5:{id}+::{body}"),
        None => format!("5:::{body}"),
    }
}

type Acks = Arc<Mutex<HashMap<u64, oneshot::Sender<Vec<Value>>>>>;

static GENERATION: AtomicU64 = AtomicU64::new(0);

struct Connection {
    outgoing: mpsc::UnboundedSender<String>,
    acks: Acks,
    next_ack: AtomicU64,
    closed: Arc<tokio::sync::Notify>,
}

#[derive(Default)]
pub struct Realtime(Mutex<Option<Arc<Connection>>>);

fn set_cookie_value(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .find(|pair| pair.starts_with(&format!("{name}=")))
        .map(str::to_string)
}

/// Pins the socket to one backend: the socket id only exists on the server that issued it.
async fn handshake(project_id: &str) -> Result<(String, String), String> {
    let mut cookies = overleaf::stored_cookies().ok_or("logged-out")?;
    let client = overleaf::client()?;
    let script = client
        .get(format!("https://{HOST}/socket.io/socket.io.js"))
        .header(reqwest::header::COOKIE, &cookies)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(balancer) = set_cookie_value(&script, "GCLB") {
        cookies = cookies
            .split("; ")
            .filter(|pair| !pair.starts_with("GCLB="))
            .chain(std::iter::once(balancer.as_str()))
            .collect::<Vec<_>>()
            .join("; ");
    }
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let response = client
        .get(format!("https://{HOST}/socket.io/1/?t={millis}&projectId={project_id}"))
        .header(reqwest::header::COOKIE, &cookies)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if response.status().is_redirection() || response.status() == reqwest::StatusCode::FORBIDDEN {
        return Err("logged-out".into());
    }
    let body = response.text().await.map_err(|e| e.to_string())?;
    let sid = body.split(':').next().filter(|s| !s.is_empty() && !s.contains('<')).ok_or("Overleaf refused the connection")?;
    Ok((sid.to_string(), cookies))
}

fn is_project_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// Connects to a project and returns `{generation, response}` with Overleaf's `joinProjectResponse`.
/// Later events arrive as `realtime` events `{generation, name, args}`, and `realtime-closed`
/// `{generation, reason}` when the connection ends.
#[tauri::command]
pub async fn realtime_connect(
    app: AppHandle,
    state: tauri::State<'_, Realtime>,
    project_id: String,
) -> Result<Value, String> {
    if !is_project_id(&project_id) {
        return Err("not an Overleaf project id".into());
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    disconnect(&state);
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let (sid, cookies) = handshake(&project_id).await?;
    let mut request = format!("wss://{HOST}/socket.io/1/websocket/{sid}?projectId={project_id}")
        .into_client_request()
        .map_err(|e| e.to_string())?;
    let headers = request.headers_mut();
    headers.insert("Cookie", HeaderValue::from_str(&cookies).map_err(|e| e.to_string())?);
    headers.insert("Origin", HeaderValue::from_static("https://www.overleaf.com"));
    let (socket, _) = tokio_tungstenite::connect_async(request).await.map_err(|e| e.to_string())?;
    if GENERATION.load(Ordering::Relaxed) != generation {
        return Err("superseded by a newer connection".into());
    }
    let (mut sink, mut stream) = socket.split();

    let (outgoing, mut queue) = mpsc::unbounded_channel::<String>();
    let acks: Acks = Arc::default();
    let closed = Arc::new(tokio::sync::Notify::new());
    let connection = Arc::new(Connection { outgoing: outgoing.clone(), acks: acks.clone(), next_ack: AtomicU64::new(1), closed: closed.clone() });
    *state.0.lock().unwrap() = Some(connection.clone());

    let (joined_tx, joined_rx) = oneshot::channel::<Result<Value, String>>();
    let writer_closed = closed.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                frame = queue.recv() => match frame {
                    Some(text) => if sink.send(Message::Text(text.into())).await.is_err() { break },
                    None => break,
                },
                _ = writer_closed.notified() => break,
            }
        }
        let _ = sink.send(Message::Text("0::".into())).await;
        let _ = sink.close().await;
    });

    tauri::async_runtime::spawn(async move {
        let mut joined = Some(joined_tx);
        let mut reason = "Overleaf closed the connection".to_string();
        loop {
            let message = tokio::select! {
                message = stream.next() => message,
                _ = closed.notified() => { reason = "closed".into(); break }
            };
            let Some(Ok(message)) = message else { break };
            let Message::Text(text) = message else { continue };
            match parse_frame(&text) {
                Frame::Heartbeat => {
                    let _ = outgoing.send("2::".into());
                }
                Frame::Ack { id, args } => {
                    if let Some(waiter) = acks.lock().unwrap().remove(&id) {
                        let _ = waiter.send(args);
                    }
                }
                Frame::Event { name, args, .. } => match name.as_str() {
                    "joinProjectResponse" => {
                        if let Some(tx) = joined.take() {
                            let response = args.first().cloned().unwrap_or(Value::Null);
                            let _ = tx.send(Ok(json!({ "generation": generation, "response": response })));
                        }
                    }
                    "connectionRejected" => {
                        let message = args.first().and_then(|a| a["message"].as_str()).unwrap_or("rejected").to_string();
                        if let Some(tx) = joined.take() {
                            let _ = tx.send(Err(message.clone()));
                        }
                        reason = message;
                    }
                    _ => {
                        let _ = app.emit("realtime", json!({ "generation": generation, "name": name, "args": args }));
                    }
                },
                Frame::Disconnect => break,
                Frame::Error(message) => reason = message,
                Frame::Connect | Frame::Other => {}
            }
        }
        acks.lock().unwrap().clear();
        if let Some(tx) = joined.take() {
            let _ = tx.send(Err(reason.clone()));
        }
        let _ = app.emit("realtime-closed", json!({ "generation": generation, "reason": reason }));
    });

    match tokio::time::timeout(Duration::from_secs(20), joined_rx).await {
        Ok(Ok(result)) => result,
        _ => {
            disconnect(&state);
            Err("Overleaf didn't answer in time".into())
        }
    }
}

fn disconnect(state: &Realtime) {
    if let Some(connection) = state.0.lock().unwrap().take() {
        connection.closed.notify_waiters();
        connection.closed.notify_one();
    }
}

#[tauri::command]
pub fn realtime_disconnect(state: tauri::State<'_, Realtime>) {
    disconnect(&state);
}

/// Sends an event; with `ack`, waits for and returns the server's reply arguments.
#[tauri::command]
pub async fn realtime_emit(
    state: tauri::State<'_, Realtime>,
    name: String,
    args: Vec<Value>,
    ack: bool,
) -> Result<Vec<Value>, String> {
    let connection = state.0.lock().unwrap().clone().ok_or("not connected to Overleaf")?;
    if !ack {
        connection.outgoing.send(event_frame(&name, &args, None)).map_err(|_| "connection closed")?;
        return Ok(Vec::new());
    }
    let id = connection.next_ack.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    connection.acks.lock().unwrap().insert(id, tx);
    connection.outgoing.send(event_frame(&name, &args, Some(id))).map_err(|_| "connection closed")?;
    match tokio::time::timeout(Duration::from_secs(30), rx).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(_)) => Err("connection closed".into()),
        Err(_) => {
            connection.acks.lock().unwrap().remove(&id);
            Err(format!("Overleaf didn't answer {name}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_acks_and_control_frames() {
        assert_eq!(parse_frame("2::"), Frame::Heartbeat);
        assert_eq!(parse_frame("1::"), Frame::Connect);
        assert_eq!(parse_frame("0::"), Frame::Disconnect);
        assert_eq!(
            parse_frame(r#"5:::{"name":"otUpdateApplied","args":[{"doc":"d","v":3}]}"#),
            Frame::Event { ack: None, name: "otUpdateApplied".into(), args: vec![json!({"doc":"d","v":3})] }
        );
        assert_eq!(
            parse_frame(r#"6:::7+[null,["a:b"],12]"#),
            Frame::Ack { id: 7, args: vec![Value::Null, json!(["a:b"]), json!(12)] }
        );
        assert_eq!(parse_frame("6:::3"), Frame::Ack { id: 3, args: vec![] });
        assert_eq!(
            parse_frame(r#"5:3+::{"name":"x","args":[]}"#),
            Frame::Event { ack: Some(3), name: "x".into(), args: vec![] }
        );
    }

    #[test]
    fn formats_events_with_and_without_acks() {
        assert_eq!(event_frame("leaveDoc", &[json!("d")], None), r#"5:::{"args":["d"],"name":"leaveDoc"}"#);
        assert_eq!(event_frame("joinDoc", &[json!("d")], Some(4)), r#"5:4+::{"args":["d"],"name":"joinDoc"}"#);
    }

    #[test]
    fn project_ids_are_hex() {
        assert!(is_project_id("6b0f4c3f67f49ac558f2c147"));
        assert!(!is_project_id("../x"));
    }
}
