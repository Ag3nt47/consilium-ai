//! What a command-line AI's output says of the answer it is writing, for live replies (`draft`).
//!
//! - Claude Code sends its answer in pieces when asked (`--include-partial-messages`), and each
//!   finished message as well.
//! - Codex sends each message when it is finished; between two of them it may work for a while.
//! - Antigravity sends pieces. Its reasoning comes in steps of another type and in a field of
//!   its own, and neither is read here.
//! - Gemini CLI, as Consilium runs it, says nothing until the end.
//!
//! What a helper the AI started says to that AI is not the answer, so it is left out.

use super::Kind;
use serde_json::Value;

/// Asks Claude Code for its answer in pieces.
pub(super) const PARTIAL: &str = "--include-partial-messages";

/// Whether Claude Code stopped because it does not know `PARTIAL`. It reads its options before
/// anything else, so nothing was run and the same request may be sent again without it. When it
/// was gone before the request could be handed over, that too means that nothing was run.
pub(super) fn does_not_know_partial(error: &str) -> bool {
    error.contains("unknown option") && error.contains(PARTIAL) || error.starts_with("couldn't send the prompt to ")
}

#[derive(Default)]
pub(super) struct Reader {
    /// Claude: this run sends pieces, so its finished messages say nothing new.
    in_pieces: bool,
    /// Antigravity: the last step was part of an answer.
    answering: bool,
}

impl Reader {
    /// Reads one line of output. True when the line was only a piece of a message, which no
    /// other reader needs: the finished message follows with everything in it.
    pub(super) fn line(&mut self, kind: Kind, line: &str) -> bool {
        // Most lines of a run without a draft are not worth reading twice.
        if !crate::draft::wanted() {
            return false;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else { return false };
        match kind {
            Kind::ClaudeCode => self.claude(&event),
            Kind::Codex => {
                if event["type"] == "item.completed" && event["item"]["type"] == "agent_message" {
                    crate::draft::set(event["item"]["text"].as_str().unwrap_or_default());
                }
                false
            }
            Kind::Antigravity => {
                self.antigravity(&event);
                false
            }
            Kind::GeminiCli | Kind::XaiApi | Kind::DeepSeekApi | Kind::CustomApi => false,
        }
    }

    fn claude(&mut self, event: &Value) -> bool {
        let own = event["parent_tool_use_id"].is_null();
        if event["type"] == "stream_event" {
            self.in_pieces = true;
            let piece = &event["event"];
            if own {
                match piece["type"].as_str() {
                    Some("message_start") => crate::draft::begin("", false),
                    Some("content_block_delta") if piece["delta"]["type"] == "text_delta" => {
                        crate::draft::add(piece["delta"]["text"].as_str().unwrap_or_default());
                    }
                    Some("content_block_stop") => crate::draft::passage_done(),
                    _ => {}
                }
            }
            return true;
        }
        if event["type"] == "assistant" && own && !self.in_pieces {
            let text: Vec<&str> = event["message"]["content"].as_array().into_iter().flatten()
                .filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect();
            if !text.is_empty() {
                crate::draft::set(&text.join("\n\n"));
            }
        }
        false
    }

    fn antigravity(&mut self, event: &Value) {
        if event["event"] != "step_update" {
            return;
        }
        let step = &event["step_update"];
        if step["step_type"] != "agent_response" {
            if std::mem::take(&mut self.answering) {
                crate::draft::passage_done();
            }
            return;
        }
        if let Some(text) = step["text_delta"].as_str() {
            if !std::mem::replace(&mut self.answering, true) {
                crate::draft::begin("", false);
            }
            crate::draft::add(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    async fn drafts(kind: Kind, lines: &[Value]) -> Vec<String> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        let sink: crate::draft::Sink = Arc::new(move |text| into.lock().unwrap().push(text));
        crate::draft::shown(Some(sink), async {
            let mut reader = Reader::default();
            for line in lines {
                let only_a_piece = reader.line(kind, &line.to_string());
                assert_eq!(only_a_piece, line["type"] == "stream_event");
            }
        })
        .await;
        let seen = seen.lock().unwrap();
        seen.clone()
    }

    fn piece(event: Value) -> Value {
        json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null, "session_id": "s" })
    }

    fn text(text: &str) -> Value {
        piece(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": text } }))
    }

    #[tokio::test]
    async fn claude_shows_the_message_being_written_and_nothing_else() {
        let end = || piece(json!({ "type": "content_block_stop", "index": 0 }));
        let start = || piece(json!({ "type": "message_start" }));
        let mut helper = text("the helper's own words");
        helper["parent_tool_use_id"] = json!("toolu_1");
        let seen = drafts(Kind::ClaudeCode, &[
            start(),
            piece(json!({ "type": "content_block_delta", "delta": { "type": "thinking_delta", "thinking": "private plan" } })),
            text("Reading the "), text("pager."), end(),
            piece(json!({ "type": "content_block_delta", "delta": { "type": "input_json_delta", "partial_json": "{\"command\":\"rm" } })),
            helper,
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Reading the pager." }] }, "parent_tool_use_id": null }),
            start(), text("Fixed."), end(),
        ]).await;
        assert_eq!(seen, ["", "Reading the", "Reading the pager.", "Fixed."]);
    }

    #[tokio::test]
    async fn an_older_claude_shows_each_finished_message() {
        let said = |text: &str, helper: Value| json!({ "type": "assistant", "parent_tool_use_id": helper, "message": { "content": [
            { "type": "thinking", "thinking": "private plan" }, { "type": "text", "text": text }, { "type": "tool_use", "name": "Bash" },
        ] } });
        let seen = drafts(Kind::ClaudeCode, &[said("Reading.", Value::Null), said("inside", json!("toolu_1")), said("Fixed.", Value::Null)]).await;
        assert_eq!(seen, ["", "Reading.", "Fixed."]);
    }

    #[tokio::test]
    async fn codex_shows_each_message_when_it_is_finished() {
        let item = |kind: &str, text: &str| json!({ "type": "item.completed", "item": { "type": kind, "text": text } });
        let seen = drafts(Kind::Codex, &[item("reasoning", "private plan"), item("agent_message", "Looking."), item("agent_message", "Found it.")]).await;
        assert_eq!(seen, ["", "Looking.", "Found it."]);
    }

    #[tokio::test]
    async fn antigravity_shows_its_answer_and_never_its_reasoning() {
        let step = |kind: &str, text: &str| json!({ "event": "step_update", "step_update": { "step_type": kind, "text_delta": text, "thinking": "private plan" } });
        let seen = drafts(Kind::Antigravity, &[
            step("thinking", "private "), step("agent_response", "Reading "), step("agent_response", "now."),
            step("tool_call", "private "), step("agent_response", "Done "), step("reasoning", "private "),
            json!({ "event": "step_update", "step_update": { "text_delta": "no type, so not shown " } }),
        ]).await;
        assert_eq!(seen, ["", "Reading", "Reading now.", "Done"]);
    }

    #[test]
    fn only_a_claude_that_ran_nothing_is_asked_again() {
        assert!(does_not_know_partial("Claude CLI ended before reporting a final result (exit 1): error: unknown option '--include-partial-messages'"));
        assert!(does_not_know_partial("couldn't send the prompt to Claude: broken pipe"));
        assert!(!does_not_know_partial("Claude CLI ended before reporting a final result (exit 1): usage limit reached"));
        assert!(!does_not_know_partial("unknown option '--verbose'"));
    }
}
