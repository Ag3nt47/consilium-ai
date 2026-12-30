//! Just enough HTTP/1.1 to serve the gateway: one request on each connection, small, and quickly
//! sent. Anything unusual is refused and not interpreted.

use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_HEAD: usize = 16 * 1024;
pub(super) const MAX_BODY: usize = 64 * 1024;
const READ_TIME: Duration = Duration::from_secs(15);
const WRITE_TIME: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The header, if it was sent exactly once.
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(key, _)| key == name);
        match (found.next(), found.next()) { (Some((_, value)), None) => Some(value), _ => None }
    }
    pub fn has(&self, name: &str) -> bool {
        self.headers.iter().any(|(key, _)| key == name)
    }
}

pub(super) struct Answer {
    pub status: u16,
    pub kind: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

impl Answer {
    pub fn json(status: u16, body: &serde_json::Value) -> Self {
        Self { status, kind: "application/json", headers: vec![], body: body.to_string() }
    }
    pub fn problem(status: u16, why: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": why }))
    }
    pub fn with(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }
}

pub(super) async fn read<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Request, Answer> {
    tokio::time::timeout(READ_TIME, read_all(stream)).await.unwrap_or_else(|_| Err(Answer::problem(408, "The request took too long.")))
}

async fn more<S: AsyncRead + Unpin>(stream: &mut S, raw: &mut Vec<u8>) -> Result<(), Answer> {
    let mut buffer = [0u8; 4096];
    match stream.read(&mut buffer).await {
        Ok(count) if count > 0 => { raw.extend_from_slice(&buffer[..count]); Ok(()) }
        _ => Err(Answer::problem(400, "The request broke off.")),
    }
}

fn line_end(raw: &[u8], from: usize) -> Option<usize> {
    raw.get(from..)?.windows(2).position(|pair| pair == b"\r\n").map(|at| from + at)
}

async fn read_all<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Request, Answer> {
    let bad = |why: &str| Answer::problem(400, why);
    let mut raw = Vec::new();
    let end = loop {
        if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") { break at; }
        if raw.len() > MAX_HEAD { return Err(Answer::problem(431, "The headers are too long.")); }
        more(stream, &mut raw).await?;
    };
    if end > MAX_HEAD { return Err(Answer::problem(431, "The headers are too long.")); }
    let mut request = head(&raw[..end]).ok_or_else(|| bad("That is not a request this gateway reads."))?;
    let mut rest = raw.split_off(end + 4);
    let (chunked, length) = (request.has("transfer-encoding"), request.has("content-length"));
    if chunked {
        // Both would let two readers see two different requests.
        if length || !request.header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
            return Err(bad("The length of the request is not clear."));
        }
        request.body = chunks(stream, &mut rest).await?;
    } else if length {
        let length = request.header("content-length").filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|value| value.parse::<usize>().ok()).ok_or_else(|| bad("The length of the request is not clear."))?;
        if length > MAX_BODY { return Err(Answer::problem(413, "The request is too large.")); }
        while rest.len() < length { more(stream, &mut rest).await?; }
        rest.truncate(length);
        request.body = rest;
    }
    Ok(request)
}

async fn chunks<S: AsyncRead + Unpin>(stream: &mut S, raw: &mut Vec<u8>) -> Result<Vec<u8>, Answer> {
    let bad = || Answer::problem(400, "The request could not be read.");
    let (mut at, mut body) = (0, Vec::new());
    loop {
        let end = loop {
            if let Some(end) = line_end(raw, at) { break end; }
            if raw.len() - at > 256 { return Err(bad()); }
            more(stream, raw).await?;
        };
        let size = std::str::from_utf8(&raw[at..end]).ok().map(|line| line.split(';').next().unwrap_or_default().trim())
            .filter(|size| (1..=8).contains(&size.len()) && size.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|size| usize::from_str_radix(size, 16).ok()).ok_or_else(bad)?;
        if size == 0 { return Ok(body); }
        if body.len() + size > MAX_BODY { return Err(Answer::problem(413, "The request is too large.")); }
        let start = end + 2;
        while raw.len() < start + size + 2 { more(stream, raw).await?; }
        if &raw[start + size..start + size + 2] != b"\r\n" { return Err(bad()); }
        body.extend_from_slice(&raw[start..start + size]);
        at = start + size + 2;
    }
}

fn head(raw: &[u8]) -> Option<Request> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut lines = text.split("\r\n");
    let first: Vec<&str> = lines.next()?.split(' ').collect();
    let [method, target, version] = first.as_slice() else { return None };
    if !matches!(*version, "HTTP/1.1" | "HTTP/1.0") || !target.starts_with('/') || !target.bytes().all(|b| b.is_ascii_graphic()) || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let headers = lines.map(|line| {
        let (name, value) = line.split_once(':')?;
        let fine = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) && !value.chars().any(|c| c.is_control() && c != '\t');
        fine.then(|| (name.to_ascii_lowercase(), value.trim().to_owned()))
    }).collect::<Option<Vec<_>>>()?;
    Some(Request { method: (*method).into(), path: path.into(), query: query.into(), headers, body: vec![] })
}

pub(super) async fn write<S: AsyncWrite + Unpin>(stream: &mut S, answer: &Answer) {
    let more: String = answer.headers.iter().map(|(name, value)| format!("{name}: {}\r\n", value.replace(['\r', '\n'], " "))).collect();
    let text = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n{more}\r\n{}",
        answer.status, if answer.status < 400 { "OK" } else { "Refused" }, answer.kind, answer.body.len(), answer.body);
    let _ = tokio::time::timeout(WRITE_TIME, async {
        let _ = stream.write_all(text.as_bytes()).await;
        let _ = stream.shutdown().await;
    }).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn given(text: &str) -> Result<Request, u16> {
        read(&mut text.as_bytes()).await.map_err(|answer| answer.status)
    }

    #[tokio::test]
    async fn a_plain_and_a_chunked_request_read_the_same() {
        let plain = given("POST /v1/x?a=b HTTP/1.1\r\nHost: h\r\nContent-Length: 4\r\n\r\nabcd").await.unwrap();
        assert_eq!((plain.path.as_str(), plain.query.as_str(), plain.body.as_slice(), plain.header("host")), ("/v1/x", "a=b", &b"abcd"[..], Some("h")));
        let chunked = given("POST /v1/x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n1;x=y\r\nd\r\n0\r\n\r\n").await.unwrap();
        assert_eq!(chunked.body, b"abcd");
    }

    #[tokio::test]
    async fn unclear_large_and_broken_requests_are_refused() {
        for (text, status) in [
            ("POST / HTTP/1.1\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: 4\r\nContent-Length: 5\r\n\r\nabcde", 400),
            ("POST / HTTP/1.1\r\nContent-Length: +4\r\n\r\nabcd", 400),
            ("POST / HTTP/1.1\r\nContent-Length: 65537\r\n\r\n", 413),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n10001\r\n", 413),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: 9\r\n\r\nabcd", 400),
            ("GET http://other/ HTTP/1.1\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\n folded: x\r\n\r\n", 400),
            ("GET /\r\n\r\n", 400),
        ] {
            assert_eq!(given(text).await.unwrap_err(), status, "{text}");
        }
        assert_eq!(given(&format!("GET / HTTP/1.1\r\nA: {}\r\n\r\n", "x".repeat(MAX_HEAD))).await.unwrap_err(), 431);
        let twice = given("GET / HTTP/1.1\r\nAuthorization: a\r\nAuthorization: b\r\n\r\n").await.unwrap();
        assert!(twice.header("authorization").is_none(), "two keys are no key");
    }
}
