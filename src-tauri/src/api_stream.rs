//! Reading a chat-completions answer that arrives in pieces, for live replies (`draft`).
//!
//! The pieces are put back together into the one JSON answer the same server gives when it is
//! not asked for pieces, so everything after this (reasoning taken out, tokens counted, a shaped
//! reply decoded) is the code that has always read it. An answer that stops partway is an error,
//! never a short reply: half a command must not look like a whole one.

use crate::web_answer::{self, Unread};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// After the last piece some servers send the token counts; one that then neither says it is
/// done nor hangs up is not waited for longer than this.
const AFTER_THE_END: Duration = Duration::from_secs(3);
/// Every word of an answer in pieces comes in some hundred bytes of its own, so more is let through
/// than of a whole one.
const MOST_IN_PIECES: usize = 8 * web_answer::MOST;

pub struct Answer {
    pub status: StatusCode,
    /// The answer as one JSON object, or an error's text as the server sent it.
    pub body: String,
    /// The pieces ended without the server saying that the answer was complete.
    unfinished: bool,
}

pub enum Broken {
    Connection(reqwest::Error),
    Said(String),
}

impl Answer {
    /// Whether to ask again without pieces: the server refused a request it may take otherwise,
    /// or never says when an answer is complete. Not when it refused for the prompt's size,
    /// which `too_long` recognises and which has its own second try.
    pub fn pieces_unwelcome(&self, too_long: impl Fn(&str) -> bool) -> bool {
        self.unfinished || matches!(self.status.as_u16(), 400 | 404 | 405 | 406 | 415 | 422 | 501) && !too_long(&self.body)
    }
}

/// Servers that refused pieces since Consilium started, so each is asked for them once.
fn refusals() -> &'static Mutex<HashSet<String>> {
    static REFUSALS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    REFUSALS.get_or_init(Default::default)
}

pub fn refused(base_url: &str) -> bool {
    refusals().lock().unwrap().contains(base_url)
}

pub fn note_refusal(base_url: &str) {
    refusals().lock().unwrap().insert(base_url.to_string());
}

pub fn ask_for_pieces(body: &mut Value) {
    body["stream"] = json!(true);
    // Without this the token counts are left out of an answer in pieces.
    body["stream_options"] = json!({ "include_usage": true });
}

pub fn ask_for_the_whole(body: &mut Value) {
    body["stream"] = json!(false);
    if let Some(fields) = body.as_object_mut() {
        fields.remove("stream_options");
    }
}

/// Reads an answer to its end, reporting it as it grows when it comes in pieces.
pub async fn read(mut response: reqwest::Response) -> Result<Answer, Broken> {
    let status = response.status();
    let in_pieces = response.headers().get(reqwest::header::CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok()).is_some_and(|kind| {
            let kind = kind.to_ascii_lowercase();
            // Ollama's own endpoint sends one JSON object a line instead of events.
            kind.starts_with("text/event-stream") || kind.starts_with("application/x-ndjson")
        });
    if !status.is_success() {
        return Ok(Answer { status, body: web_answer::refusal(response).await, unfinished: false });
    }
    if !in_pieces {
        let body = web_answer::text(response).await.map_err(|why| match why {
            Unread::Broken(error) => Broken::Connection(error),
            other => Broken::Said(other.to_string()),
        })?;
        return Ok(Answer { status, body: crate::ollama_window::completion(body), unfinished: false });
    }
    let mut pieces = Pieces::default();
    let mut waiting = Vec::new();
    let mut received = 0;
    while !pieces.done {
        let chunk = if pieces.ended() {
            match tokio::time::timeout(AFTER_THE_END, response.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                // The answer itself is complete, whatever happens to the connection now.
                _ => break,
            }
        } else {
            match response.chunk().await.map_err(Broken::Connection)? {
                Some(chunk) => chunk,
                None => break,
            }
        };
        received += chunk.len();
        if received > MOST_IN_PIECES {
            return Err(Broken::Said(Unread::TooLarge.to_string()));
        }
        // Cut at line ends only, on the bytes: a chunk may end inside a letter.
        waiting.extend_from_slice(&chunk);
        while let Some(end) = waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = waiting.drain(..=end).collect();
            pieces.line(&String::from_utf8_lossy(&line)).map_err(Broken::Said)?;
        }
    }
    if !waiting.is_empty() {
        pieces.line(&String::from_utf8_lossy(&waiting)).map_err(Broken::Said)?;
    }
    crate::draft::passage_done();
    Ok(Answer { status, unfinished: !pieces.ended(), body: pieces.whole().to_string() })
}

#[derive(Default)]
struct Pieces {
    content: String,
    /// Reasoning beside the answer, under either name servers use. Kept for the local work log,
    /// as in a whole answer; never reported to the draft.
    reasoning_content: String,
    reasoning: String,
    finish: Option<Value>,
    usage: Value,
    timings: Value,
    done: bool,
}

impl Pieces {
    fn ended(&self) -> bool {
        self.done || self.finish.is_some()
    }

    fn line(&mut self, line: &str) -> Result<(), String> {
        if line.starts_with('{') {
            return self.native_line(line);
        }
        // Other fields, comments sent to keep the connection open, and blank lines say nothing.
        let Some(data) = line.trim_end().strip_prefix("data:").map(str::trim) else { return Ok(()) };
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let Ok(piece) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        if let Some(error) = piece.get("error").filter(|error| !error.is_null()) {
            let said = error["message"].as_str().or_else(|| error.as_str()).unwrap_or("the server reported an error");
            return Err(format!("the reply broke off: {}", said.chars().take(300).collect::<String>()));
        }
        for (field, kept) in [("usage", &mut self.usage), ("timings", &mut self.timings)] {
            if piece[field].is_object() {
                *kept = piece[field].clone();
            }
        }
        let choice = &piece["choices"][0];
        let delta = &choice["delta"];
        for (field, kept) in [("reasoning_content", &mut self.reasoning_content), ("reasoning", &mut self.reasoning)] {
            kept.push_str(delta[field].as_str().unwrap_or_default());
        }
        if let Some(text) = delta["content"].as_str().filter(|text| !text.is_empty()) {
            self.content.push_str(text);
            crate::draft::add(text);
        }
        if !choice["finish_reason"].is_null() {
            self.finish = Some(choice["finish_reason"].clone());
        }
        Ok(())
    }

    /// One line of an answer from Ollama's own endpoint (`ollama_window`).
    fn native_line(&mut self, line: &str) -> Result<(), String> {
        let Ok(piece) = serde_json::from_str::<Value>(line) else { return Ok(()) };
        if let Some(said) = piece["error"].as_str() {
            return Err(format!("the reply broke off: {}", said.chars().take(300).collect::<String>()));
        }
        if !crate::ollama_window::is_native(&piece) {
            return Ok(());
        }
        self.reasoning.push_str(piece["message"]["thinking"].as_str().unwrap_or_default());
        if let Some(text) = piece["message"]["content"].as_str().filter(|text| !text.is_empty()) {
            self.content.push_str(text);
            crate::draft::add(text);
        }
        if piece["done"] == true {
            self.done = true;
            self.finish = Some(piece["done_reason"].clone());
            self.usage = crate::ollama_window::usage(&piece);
        }
        Ok(())
    }

    fn whole(&self) -> Value {
        let mut message = json!({ "role": "assistant", "content": self.content });
        for (field, text) in [("reasoning_content", &self.reasoning_content), ("reasoning", &self.reasoning)] {
            if !text.is_empty() {
                message[field] = json!(text);
            }
        }
        let mut answer = json!({ "choices": [{ "index": 0, "message": message, "finish_reason": self.finish }] });
        for (field, value) in [("usage", &self.usage), ("timings", &self.timings)] {
            if !value.is_null() {
                answer[field] = value.clone();
            }
        }
        answer
    }
}

#[cfg(test)]
#[path = "api_stream_tests.rs"]
pub(crate) mod tests;
