//! Loopback HTTP fixture for tests that supply their own response script.

use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What a request is answered with: a status, headers of its own, and a body.
pub type Answer = (u16, String, String);
type Script = dyn Fn(&str, &Value) -> Answer + Send + Sync;

pub struct Server {
    pub url: String,
    /// Every request in the order it came: the path and the body.
    pub seen: Arc<Mutex<Vec<(String, Value)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    pub fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

pub fn ok(body: Value) -> Answer {
    (200, String::new(), body.to_string())
}

pub async fn serve(script: impl Fn(&str, &Value) -> Answer + Send + Sync + 'static) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, script): (_, Arc<Script>) = (seen.clone(), Arc::new(script));
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (log, script) = (log.clone(), script.clone());
            tokio::spawn(async move {
                let (mut raw, mut buffer) = (Vec::new(), [0u8; 8192]);
                let (start, length) = loop {
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..at]).to_ascii_lowercase();
                        let length: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if raw.len() >= at + 4 + length {
                            break (at + 4, length);
                        }
                    }
                    match socket.read(&mut buffer).await {
                        Ok(n) if n > 0 => raw.extend_from_slice(&buffer[..n]),
                        _ => return,
                    }
                };
                let head = String::from_utf8_lossy(&raw[..start]).to_string();
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                let body: Value =
                    serde_json::from_slice(&raw[start..start + length]).unwrap_or_default();
                log.lock().unwrap().push((path.clone(), body.clone()));
                let (status, headers, answer) = script(&path, &body);
                let reply = format!("HTTP/1.1 {status} X\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    Server { url, seen, task }
}
