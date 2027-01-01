//! A generated card or scene answer is already addressed. Neither free-form text in a
//! field nor a linked machine's default broadcast may select another recipient.
use serde_json::Value;

pub(super) const UNAVAILABLE: &str =
    "The AI that posted this card is unavailable. No reply was sent.";

#[derive(Debug, PartialEq)]
pub(super) struct Reply {
    pub agent: String,
    pub node: String,
    pub handle: String,
}

/// Leave ordinary messages, legacy lines and explicit change requests alone.
pub(super) fn read(text: &str) -> Result<Option<Reply>, String> {
    let text = text.trim();
    let Some(body) = text
        .strip_prefix("WIDGET-ACTION:")
        .or_else(|| text.strip_prefix("SCENE-ACTION:"))
    else {
        return Ok(None);
    };
    let value: Value = match serde_json::from_str(body) {
        Ok(value) => value,
        // A person discussing the scene protocol may start a normal message with its name.
        Err(_) if text.starts_with("SCENE-ACTION:") && !body.contains("\"recipient\"") => {
            return Ok(None)
        }
        Err(_) => return Err(UNAVAILABLE.into()),
    };
    let Some(target) = value.get("recipient") else {
        return Ok(None);
    };
    let field = |key: &str| target.get(key).and_then(Value::as_str).ok_or(UNAVAILABLE);
    let agent = field("agent")?;
    let node = field("node")?;
    let handle = field("handle")?;
    let valid = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    };
    if agent.is_empty()
        || agent.len() > 64
        || !valid(agent)
        || matches!(agent, "everyone" | "all" | "human" | "consilium")
        || node.len() > 64
        || !valid(node)
        || field("event")?.is_empty()
        || body.matches('@').count() != 1
        || if node.is_empty() {
            handle != format!("@{agent}")
        } else {
            !handle.starts_with(&format!("@{agent}-"))
        }
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(Some(Reply {
        agent: agent.into(),
        node: node.into(),
        handle: handle.into(),
    }))
}

impl Reply {
    /// An unqualified handle belongs only to the sending computer. A qualified
    /// one names an authenticated node, even if another peer has the same label.
    pub(super) fn targets(&self, here: &str, imported: bool) -> Vec<String> {
        let local = if self.node.is_empty() {
            !imported
        } else {
            self.node == here
        };
        if local {
            vec![self.agent.clone()]
        } else {
            vec![]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(agent: &str, node: &str, handle: &str) -> String {
        format!(
            "WIDGET-ACTION: {}",
            serde_json::json!({
                "widget_id": "trip", "version": 1, "action": "submit",
                "payload": {}, "recipient": {"agent":agent, "event":"e1", "node":node, "handle":handle}
            })
        )
    }

    #[test]
    fn scene_choices_use_the_same_exact_address_without_changing_legacy_messages() {
        let local = r#"SCENE-ACTION: {"storyline_id":"s","window":"w","action_id":"a","label":"\u0040all","recipient":{"agent":"gpt","event":"e1","handle":"@gpt","node":""}}"#;
        let reply = read(local).unwrap().unwrap();
        assert_eq!(reply.targets("here", false), ["gpt"]);
        assert!(reply.targets("other", true).is_empty());
        assert!(read(&local.replace(r"\u0040all", "@all")).is_err());
        let remote =
            answer("claude", "other", "@claude-mac").replace("WIDGET-ACTION:", "SCENE-ACTION:");
        let reply = read(&remote).unwrap().unwrap();
        assert!(reply.targets("here", false).is_empty());
        assert_eq!(reply.targets("other", true), ["claude"]);
        assert!(reply.targets("third", true).is_empty());
        assert_eq!(read("SCENE-ACTION: is a message prefix"), Ok(None));
        assert_eq!(
            read(r#"SCENE-ACTION: {"action_id":"a","window":"w","storyline_id":"s"}"#),
            Ok(None)
        );
    }

    #[test]
    fn a_local_answer_never_wakes_linked_members() {
        let reply = read(&answer("gpt", "", "@gpt")).unwrap().unwrap();
        assert_eq!(reply.targets("a", false), ["gpt"]);
        assert!(reply.targets("b", true).is_empty());
        assert!(reply.targets("", true).is_empty());
    }

    #[test]
    fn a_remote_custom_ai_is_addressed_only_on_its_node() {
        let text = answer("custom", "b", "@custom-mac");
        let reply = read(&text).unwrap().unwrap();
        assert!(reply.targets("a", false).is_empty());
        assert_eq!(reply.targets("b", true), ["custom"]);
        assert!(reply.targets("c", true).is_empty());
        assert!(reply.targets("", true).is_empty());
        assert!(read(&text.replace("trip", "@everyone")).is_err());
        assert!(read(&text.replace("trip", r"\u0040everyone")).is_ok());
    }

    #[test]
    fn bad_routes_are_refused_without_reinterpreting_prose_or_old_cards() {
        for text in [
            answer("all", "", "@all"),
            answer("gpt", "", "@claude"),
            answer("gpt", "b", "@gpt"),
            "WIDGET-ACTION: {\"recipient\":null}".into(),
        ] {
            assert!(read(&text).is_err());
        }
        for text in [
            "ordinary text",
            "quoted WIDGET-ACTION: {}",
            r#"WIDGET-ACTION: {"action":"request_change"}"#,
        ] {
            assert_eq!(read(text), Ok(None));
        }
    }
}
