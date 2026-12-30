//! A web server on this computer for the tests, scripted by each of them.

use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
pub(crate) struct Asked {
    pub method: String,
    /// With the query, as it came.
    pub path: String,
    head: String,
    pub body: String,
}

impl Asked {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).filter_map(|line| line.split_once(':')).find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
    }
    /// One value of the query, with %XX undone.
    pub fn query(&self, name: &str) -> Option<String> {
        reqwest::Url::parse(&format!("http://x{}", self.path)).ok()?.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    }
}

/// A status, more header lines (each ending in \r\n), and a body.
pub(crate) type Answer = (u16, String, String);
type Script = dyn Fn(&Asked) -> Answer + Send + Sync;

pub(crate) fn ok(body: Value) -> Answer {
    (200, String::new(), body.to_string())
}

pub(crate) struct Server {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Asked>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) async fn serve(script: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, script): (_, Arc<Script>) = (seen.clone(), Arc::new(script));
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (log, script) = (log.clone(), script.clone());
            tokio::spawn(async move {
                let (mut raw, mut buffer) = (Vec::new(), [0u8; 8192]);
                let (head, body) = loop {
                    if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..at]).into_owned();
                        let length: usize = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
                        if raw.len() >= at + 4 + length {
                            break (head, String::from_utf8_lossy(&raw[at + 4..at + 4 + length]).into_owned());
                        }
                    }
                    match socket.read(&mut buffer).await {
                        Ok(count) if count > 0 => raw.extend_from_slice(&buffer[..count]),
                        _ => return,
                    }
                };
                let mut words = head.split_whitespace();
                let asked = Asked { method: words.next().unwrap_or_default().into(), path: words.next().unwrap_or_default().into(), body, head: head.clone() };
                log.lock().unwrap().push(asked.clone());
                let (status, headers, answer) = script(&asked);
                let reply = format!("HTTP/1.1 {status} X\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    Server { url, seen, task }
}
