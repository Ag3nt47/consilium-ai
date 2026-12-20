//! Structured cloud review of command boxes written by local models.
//!
//! A cloud AI records one decision in a `consilium-command-review` JSON fence. The stored event,
//! not a UI-supplied reviewer name or prose, supplies its identity. Every computer may record a
//! review, but only the computer that authored the command may take a terminal Deny/Execute claim.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::store::Event;

pub const REVIEW_LANG: &str = "consilium-command-review";
pub const AUDIT_LANG: &str = "consilium-command-audit";
pub const VERSION: u8 = 1;
pub const MAX_MESSAGE_CHARS: usize = 2_000;
/// A cloud decision discovered after this window is still auditable, but Execute is refused.
pub const EXECUTE_MAX_AGE_MS: u64 = 24 * 60 * 60 * 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Verify,
    Execute,
    Deny,
    Respond,
}

impl Action {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Execute | Self::Deny)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Verify => "verified",
            Self::Execute => "executed",
            Self::Deny => "denied",
            Self::Respond => "responded to",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub version: u8,
    pub source_event_id: String,
    pub index: usize,
    pub action: Action,
    #[serde(default)]
    pub message: String,
}

impl Review {
    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err("unsupported command-review version".into());
        }
        if self.source_event_id.is_empty() || self.source_event_id.len() > 256 {
            return Err("the command-review source identity is invalid".into());
        }
        if self.index > 1_024 {
            return Err("the command-review block index is invalid".into());
        }
        if self.message.chars().count() > MAX_MESSAGE_CHARS {
            return Err("the command-review message exceeds 2,000 characters".into());
        }
        if matches!(self.action, Action::Deny | Action::Respond) && self.message.trim().is_empty() {
            return Err("Deny and Respond command reviews require a reason or instruction".into());
        }
        Ok(())
    }
}

/// Strictly structured decisions in a reply. Prose containing words such as "execute" never acts.
pub fn reviews_in(text: &str) -> Vec<Review> {
    let mut blocks: Vec<crate::runcmd::Block> = crate::runcmd::fenced_blocks(text)
        .into_iter()
        .filter(|block| block.lang == REVIEW_LANG)
        .collect();
    if blocks.len() != 1 {
        return Vec::new();
    }
    let block = blocks.pop().unwrap();
    if !block.closed {
        return Vec::new();
    }
    serde_json::from_str::<Review>(&block.code)
        .ok()
        .filter(|review| review.validate().is_ok())
        .into_iter()
        .collect()
}

pub fn matching_review(
    event: &Event,
    source_event_id: &str,
    index: usize,
    action: Action,
) -> Result<Review, String> {
    let mut matches = reviews_in(&event.text).into_iter().filter(|review| {
        review.source_event_id == source_event_id
            && review.index == index
            && review.action == action
    });
    let review = matches
        .next()
        .ok_or("the stored cloud reply has no matching structured command review")?;
    if matches.next().is_some() {
        return Err(
            "the stored cloud reply contains duplicate command reviews for this box".into(),
        );
    }
    Ok(review)
}

/// Stable identity for an event on every linked copy. Unlinked conversations use the local UUID.
pub fn event_source(event: &Event) -> String {
    event.source_event.clone().unwrap_or_else(|| {
        crate::link_handle()
            .map(|link| format!("ev:{}/{}", link.node_id(), event.id))
            .unwrap_or_else(|| event.id.clone())
    })
}

#[derive(Debug, Clone)]
pub struct ResolvedSource<'a> {
    pub event: &'a Event,
    pub local: bool,
    pub origin_host: String,
}

/// Resolves a canonical source on either its origin or a linked copy without trusting `via` text.
pub fn resolve_source<'a>(
    events: &'a [Event],
    source: &str,
    local_node: &'a str,
) -> Option<ResolvedSource<'a>> {
    if let Some((node, id)) = crate::peer_sync::source_parts(source) {
        if node == local_node {
            return events
                .iter()
                .find(|event| event.id == id && event.via.is_none() && event.source_event.is_none())
                .map(|event| ResolvedSource {
                    event,
                    local: true,
                    origin_host: local_node.to_string(),
                });
        }
        return events
            .iter()
            .find(|event| event.source_event.as_deref() == Some(source))
            .map(|event| ResolvedSource {
                event,
                local: false,
                origin_host: node.to_string(),
            });
    }
    events
        .iter()
        .find(|event| event.id == source && event.via.is_none() && event.source_event.is_none())
        .map(|event| ResolvedSource {
            event,
            local: true,
            origin_host: local_node.to_string(),
        })
}

pub fn source_fingerprint(event: &Event) -> String {
    let encoded = serde_json::to_vec(&(
        &event.id,
        &event.conversation,
        &event.sender,
        &event.kind,
        &event.text,
        &event.via,
        &event.source_event,
    ))
    .unwrap_or_default();
    hex(&Sha256::digest(encoded))
}

pub fn reviewer_is_current_cloud(event: &Event, is_member: bool) -> Result<(), String> {
    if !is_member
        || event.kind != "message"
        || event.sender == "human"
        || event.sender == crate::council::CONSILIUM
        || crate::agents::is_local_id(&event.sender)
        || crate::agents::by_id(&event.sender).is_none()
    {
        return Err("only a current cloud council member may supervise a local AI command".into());
    }
    if event.via.is_some()
        && event
            .source_event
            .as_deref()
            .and_then(crate::peer_sync::source_parts)
            .is_none()
    {
        return Err("the linked cloud review has no authenticated source identity".into());
    }
    Ok(())
}

pub fn source_is_current_local(event: &Event, is_member: bool) -> Result<(), String> {
    if !is_member
        || !matches!(event.kind.as_str(), "message" | "error")
        || !crate::agents::is_local_id(&event.sender)
    {
        return Err("the reviewed command must belong to a current local AI council member".into());
    }
    Ok(())
}

pub fn inspect_block(event: &Event, index: usize) -> Result<crate::runcmd::Block, String> {
    let block = crate::runcmd::fenced_blocks(&event.text)
        .into_iter()
        .nth(index)
        .ok_or("that command box isn't in the local AI message")?;
    if !block.closed || crate::runcmd::shell_for(&block.lang).is_none() {
        return Err("cloud supervision applies only to a closed shell command box".into());
    }
    Ok(block)
}

pub fn human_only(event: &Event) -> bool {
    event.requests.iter().any(|request| {
        request
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("[human_only]")
    })
}

pub fn denial_policy(source: &Event) -> Result<(), String> {
    if human_only(source) {
        return Err("The local AI's message contains a HUMAN_ONLY request, so only the human may decide it.".into());
    }
    Ok(())
}

/// Live policy applied after a terminal cloud claim. The caller must still recheck membership,
/// provenance, source immutability and the command's one-shot receipt immediately beforehand.
pub fn execution_policy(
    access: crate::config::Access,
    source: &Event,
    review: &Event,
    block: &crate::runcmd::Block,
    now: u64,
) -> Result<(), String> {
    if access != crate::config::Access::Unrestricted {
        return Err("Execute requires the local AI to still have Full-capacity access.".into());
    }
    if now.saturating_sub(source.ts) > EXECUTE_MAX_AGE_MS
        || now.saturating_sub(review.ts) > EXECUTE_MAX_AGE_MS
    {
        return Err(
            "The command or cloud review is older than 24 hours; the human must review it again."
                .into(),
        );
    }
    if human_only(source) {
        return Err("The local AI's message contains a HUMAN_ONLY request, so only the human may authorize it.".into());
    }
    if !crate::runcmd::auto_runnable(block) {
        return Err("The command needs native human review because it is elevated, installs software, is destructive, or otherwise fails the automatic-execution safety policy.".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRecord {
    pub version: u8,
    pub conversation: String,
    pub origin_host: String,
    pub source_event_id: String,
    pub source_local_event_id: String,
    pub index: usize,
    pub action: Action,
    pub reviewer: String,
    pub review_event_id: String,
    pub review_source: String,
    pub source_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    New,
    Existing(ClaimRecord),
}

fn claim_path(root: &Path, class: &str, key: &str) -> std::path::PathBuf {
    root.join("command-supervision")
        .join(class)
        .join(hex(&Sha256::digest(key.as_bytes())))
}

fn claim(root: &Path, class: &str, key: &str, record: &ClaimRecord) -> Result<Claim, String> {
    let path = claim_path(root, class, key);
    fs::create_dir_all(path.parent().unwrap())
        .map_err(|error| format!("couldn't record cloud supervision: {error}"))?;
    let bytes = serde_json::to_vec(record).map_err(|error| error.to_string())?;
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|error| format!("couldn't record cloud supervision: {error}"))?;
            Ok(Claim::New)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let saved = fs::read(&path)
                .map_err(|error| format!("couldn't read cloud supervision claim: {error}"))?;
            serde_json::from_slice(&saved)
                .map(Claim::Existing)
                .map_err(|_| "the saved cloud supervision claim is damaged".into())
        }
        Err(error) => Err(format!("couldn't record cloud supervision: {error}")),
    }
}

/// Idempotency for one stored review event on one host.
pub fn claim_review(root: &Path, record: &ClaimRecord) -> Result<Claim, String> {
    let key = format!(
        "{}\0{}\0{}\0{}\0{:?}",
        record.conversation,
        record.review_source,
        record.source_event_id,
        record.index,
        record.action
    );
    claim(root, "reviews", &key, record)
}

/// Cross-process terminal claim, keyed by conversation + originating host + command identity.
pub fn claim_terminal(root: &Path, record: &ClaimRecord) -> Result<Claim, String> {
    let key = terminal_key(record);
    claim(root, "terminal", &key, record)
}

fn terminal_key(record: &ClaimRecord) -> String {
    format!(
        "{}\0{}\0{}\0{}",
        record.conversation, record.origin_host, record.source_local_event_id, record.index
    )
}

/// Reads a terminal claim during crash recovery without creating authority that did not exist.
pub fn existing_terminal(root: &Path, record: &ClaimRecord) -> Result<Option<ClaimRecord>, String> {
    let path = claim_path(root, "terminal", &terminal_key(record));
    match fs::read(path) {
        Ok(saved) => serde_json::from_slice(&saved)
            .map(Some)
            .map_err(|_| "the saved cloud supervision claim is damaged".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("couldn't read cloud supervision claim: {error}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStatus {
    Verified,
    Responded,
    Denied,
    Executed,
    Forwarded,
    Rejected,
    Recovered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audit {
    pub version: u8,
    pub reviewer: String,
    pub review_event_id: String,
    pub review_source: String,
    pub action: Action,
    pub status: AuditStatus,
    pub conversation: String,
    pub origin_host: String,
    pub source_event_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_local_event_id: Option<String>,
    pub source_sha256: String,
    pub index: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_event_id: Option<String>,
}

pub fn audit_text(audit: &Audit) -> Result<String, String> {
    let json = serde_json::to_string(audit).map_err(|error| error.to_string())?;
    Ok(format!(
        "Cloud supervision {} command box {} from {}.\n```{AUDIT_LANG}\n{json}\n```",
        audit.action.label(),
        audit.index + 1,
        audit.reviewer,
    ))
}

pub fn audits_in(text: &str) -> Vec<Audit> {
    crate::runcmd::fenced_blocks(text)
        .into_iter()
        .filter(|block| block.closed && block.lang == AUDIT_LANG)
        .filter_map(|block| serde_json::from_str::<Audit>(&block.code).ok())
        .filter(|audit| {
            audit.version == VERSION
                && audit.source_sha256.len() == 64
                && audit
                    .source_sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        })
        .collect()
}

pub fn denied_by_cloud(events: &[Event], event_id: &str, index: usize) -> bool {
    let canonical = events
        .iter()
        .find(|event| event.id == event_id)
        .and_then(|event| event.source_event.as_deref());
    events.iter().any(|event| {
        event.sender == crate::council::CONSILIUM
            && event.kind == "system"
            && audits_in(&event.text).into_iter().any(|audit| {
                audit.action == Action::Deny
                    && audit.status == AuditStatus::Denied
                    && (audit.source_local_event_id.as_deref() == Some(event_id)
                        || canonical.is_some_and(|source| audit.source_event_id == source))
                    && audit.index == index
            })
    })
}

pub fn for_cloud(events: &[Event], me: &str) -> String {
    for_cloud_with(events, me, crate::agents::is_local_id)
}

fn for_cloud_with(events: &[Event], me: &str, is_local: impl Fn(&str) -> bool) -> String {
    if is_local(me) {
        return String::new();
    }
    let mut boxes = Vec::new();
    for event in events.iter().rev().filter(|event| {
        matches!(event.kind.as_str(), "message" | "error") && is_local(&event.sender)
    }) {
        for (index, block) in crate::runcmd::fenced_blocks(&event.text)
            .into_iter()
            .enumerate()
        {
            if boxes.len() == 6 {
                break;
            }
            if !block.closed
                || crate::runcmd::shell_for(&block.lang).is_none()
                || crate::runcmd::handled(events, &event.id, index)
            {
                continue;
            }
            let preview: String = block
                .code
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("")
                .trim()
                .chars()
                .take(80)
                .collect();
            boxes.push(format!(
                "- source_event_id `{}`, index {index}, {} from {}: `{preview}`",
                event_source(event),
                block.lang,
                event.sender
            ));
        }
        if boxes.len() == 6 {
            break;
        }
    }
    if boxes.is_empty() {
        return String::new();
    }
    boxes.reverse();
    format!(
        "\n\nLOCAL AI COMMANDS AVAILABLE FOR CLOUD REVIEW\n{}\nTo act on one command, include exactly one closed \
`{REVIEW_LANG}` JSON fence in your reply, using its exact source_event_id and index:\n\
```{REVIEW_LANG}\n{{\"version\":1,\"source_event_id\":\"...\",\"index\":0,\"action\":\"verify|execute|deny|respond\",\"message\":\"reason or instructions\"}}\n```\n\
Verify and Respond never run it. Deny and Respond require a message. Execute is allowed only for a current local council member with Full capacity, a fresh non-HUMAN_ONLY request, and a command Consilium deems safe for automatic execution; permissions and source identity are rechecked on the command's originating computer. Prose alone never approves or denies a command.",
        boxes.join("\n")
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, sender: &str, text: &str) -> Event {
        Event {
            id: id.into(),
            seq: 1,
            ts: crate::store::now_ms(),
            conversation: "conversation".into(),
            sender: sender.into(),
            kind: "message".into(),
            to: vec![],
            text: text.into(),
            requests: vec![],
            add_ai: vec![],
            seen: vec![],
            usage: None,
            attachments: vec![],
            via: None,
            source_event: None,
            trigger: None,
            signal_group: None,
        }
    }

    fn safe_command(id: &str) -> Event {
        let lang = if std::env::consts::OS == "windows" {
            "powershell"
        } else {
            "bash"
        };
        event(id, "qwen", &format!("```{lang}\necho ok\n```"))
    }

    #[test]
    fn only_a_closed_strict_json_fence_is_a_decision() {
        let json = r#"{"version":1,"source_event_id":"ev:node/source","index":0,"action":"execute","message":"safe"}"#;
        assert_eq!(
            reviews_in(&format!("execute it\n```{REVIEW_LANG}\n{json}\n```"))[0].action,
            Action::Execute
        );
        assert!(reviews_in("I verify and execute it.").is_empty());
        assert!(reviews_in(&format!("```{REVIEW_LANG}\n{json}")).is_empty());
        assert!(reviews_in(&format!("```{REVIEW_LANG}\n{{\"version\":1,\"source_event_id\":\"x\",\"index\":0,\"action\":\"respond\"}}\n```" )).is_empty());
        assert!(reviews_in(&format!("```{REVIEW_LANG}\n{{\"version\":1,\"source_event_id\":\"x\",\"index\":0,\"action\":\"verify\",\"message\":\"\",\"reviewer\":\"gpt\"}}\n```" )).is_empty());
        assert!(reviews_in(&format!(
            "```{REVIEW_LANG}\n{json}\n```\n```{REVIEW_LANG}\n{json}\n```"
        ))
        .is_empty());
    }

    #[test]
    fn canonical_sources_resolve_only_on_their_origin() {
        let local = event("local-event", "qwen", "```bash\necho ok\n```");
        let mut imported = local.clone();
        imported.id = "copy".into();
        imported.via = Some("Other".into());
        imported.source_event = Some("ev:node-a/local-event".into());

        let on_origin = resolve_source(
            std::slice::from_ref(&local),
            "ev:node-a/local-event",
            "node-a",
        )
        .unwrap();
        assert!(on_origin.local);
        let on_copy = resolve_source(
            std::slice::from_ref(&imported),
            "ev:node-a/local-event",
            "node-b",
        )
        .unwrap();
        assert!(!on_copy.local);
        assert!(resolve_source(
            std::slice::from_ref(&imported),
            "ev:node-a/local-event",
            "node-a"
        )
        .is_none());
    }

    #[test]
    fn terminal_claims_bind_conversation_host_event_and_index_once() {
        let root =
            std::env::temp_dir().join(format!("command-supervision-{}", uuid::Uuid::new_v4()));
        let record = ClaimRecord {
            version: VERSION,
            conversation: "conversation".into(),
            origin_host: "node-a".into(),
            source_event_id: "ev:node-a/source".into(),
            source_local_event_id: "source".into(),
            index: 0,
            action: Action::Execute,
            reviewer: "gpt".into(),
            review_event_id: "review".into(),
            review_source: "ev:node-b/review".into(),
            source_sha256: "abc".into(),
        };
        assert_eq!(claim_terminal(&root, &record).unwrap(), Claim::New);
        assert_eq!(
            existing_terminal(&root, &record).unwrap(),
            Some(record.clone())
        );
        let mut competing = record.clone();
        competing.action = Action::Deny;
        competing.reviewer = "claude".into();
        assert_eq!(
            claim_terminal(&root, &competing).unwrap(),
            Claim::Existing(record)
        );
        competing.index = 1;
        assert_eq!(claim_terminal(&root, &competing).unwrap(), Claim::New);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nonterminal_reviews_never_create_terminal_authority() {
        let root =
            std::env::temp_dir().join(format!("command-supervision-{}", uuid::Uuid::new_v4()));
        let record = ClaimRecord {
            version: VERSION,
            conversation: "conversation".into(),
            origin_host: "node-a".into(),
            source_event_id: "ev:node-a/source".into(),
            source_local_event_id: "source".into(),
            index: 0,
            action: Action::Verify,
            reviewer: "gpt".into(),
            review_event_id: "review".into(),
            review_source: "ev:node-a/review".into(),
            source_sha256: "abc".into(),
        };
        assert_eq!(claim_review(&root, &record).unwrap(), Claim::New);
        assert_eq!(existing_terminal(&root, &record).unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn execute_rechecks_access_age_human_only_and_safety() {
        let now = crate::store::now_ms();
        let mut source = safe_command("source");
        source.ts = now;
        let mut review = event("review", "gpt", "review");
        review.ts = now;
        let block = inspect_block(&source, 0).unwrap();
        assert!(execution_policy(
            crate::config::Access::Unrestricted,
            &source,
            &review,
            &block,
            now
        )
        .is_ok());
        assert!(
            execution_policy(crate::config::Access::Chat, &source, &review, &block, now)
                .unwrap_err()
                .contains("Full-capacity")
        );

        source.requests = vec!["[HUMAN_ONLY] Approve this?".into()];
        assert!(denial_policy(&source)
            .unwrap_err()
            .contains("only the human"));
        assert!(execution_policy(
            crate::config::Access::Unrestricted,
            &source,
            &review,
            &block,
            now
        )
        .unwrap_err()
        .contains("HUMAN_ONLY"));
        source.requests.clear();
        review.ts = now.saturating_sub(EXECUTE_MAX_AGE_MS + 1);
        assert!(execution_policy(
            crate::config::Access::Unrestricted,
            &source,
            &review,
            &block,
            now
        )
        .unwrap_err()
        .contains("older than 24 hours"));

        review.ts = now;
        let wrong_lang = if std::env::consts::OS == "windows" {
            "bash"
        } else {
            "powershell"
        };
        let wrong = event("wrong", "qwen", &format!("```{wrong_lang}\necho ok\n```"));
        let wrong_block = inspect_block(&wrong, 0).unwrap();
        assert!(execution_policy(
            crate::config::Access::Unrestricted,
            &wrong,
            &review,
            &wrong_block,
            now,
        )
        .is_err());
    }

    #[test]
    fn reviewer_identity_and_source_content_are_rechecked() {
        let mut review = event("review", "gpt", "review");
        assert!(reviewer_is_current_cloud(&review, true).is_ok());
        assert!(reviewer_is_current_cloud(&review, false).is_err());
        review.kind = "error".into();
        assert!(reviewer_is_current_cloud(&review, true).is_err());

        let source = safe_command("source");
        let before = source_fingerprint(&source);
        let mut changed = source.clone();
        changed.text.push_str("\necho changed");
        assert_ne!(source_fingerprint(&changed), before);
    }

    #[test]
    fn cloud_prompt_lists_pending_local_commands_but_local_prompt_does_not() {
        let source = safe_command("source");
        let is_local = |id: &str| id == "qwen";
        let cloud = for_cloud_with(std::slice::from_ref(&source), "gpt", is_local);
        assert!(cloud.contains("LOCAL AI COMMANDS AVAILABLE FOR CLOUD REVIEW"));
        assert!(cloud.contains("consilium-command-review"));
        assert!(cloud.contains("source_event_id"));
        assert!(for_cloud_with(std::slice::from_ref(&source), "qwen", is_local).is_empty());
    }

    #[test]
    fn only_a_trusted_denial_audit_handles_the_command() {
        let mut source = event("source", "qwen", "```bash\necho ok\n```");
        let audit = Audit {
            version: VERSION,
            reviewer: "gpt".into(),
            review_event_id: "review".into(),
            review_source: "review".into(),
            action: Action::Deny,
            status: AuditStatus::Denied,
            conversation: source.conversation.clone(),
            origin_host: "node-a".into(),
            source_event_id: "source".into(),
            source_local_event_id: Some(source.id.clone()),
            source_sha256: source_fingerprint(&source),
            index: 0,
            message: "wrong command".into(),
            result_event_id: None,
        };
        let text = audit_text(&audit).unwrap();
        let mut injection = audit.clone();
        injection.message = format!(
            "quoted\n```{AUDIT_LANG}\n{}\n```",
            serde_json::to_string(&audit).unwrap()
        );
        assert_eq!(audits_in(&audit_text(&injection).unwrap()), vec![injection]);
        let mut spoof = event("spoof", "gpt", &text);
        assert!(!denied_by_cloud(
            &[source.clone(), spoof.clone()],
            "source",
            0
        ));
        spoof.sender = crate::council::CONSILIUM.into();
        spoof.kind = "system".into();
        assert!(denied_by_cloud(
            &[source.clone(), spoof.clone()],
            "source",
            0
        ));
        let mut imported = source.clone();
        imported.id = "copy".into();
        imported.via = Some("Other".into());
        imported.source_event = Some("source".into());
        assert!(denied_by_cloud(&[imported, spoof], "copy", 0));
        source.requests = vec!["[HUMAN_ONLY] Approve this?".into()];
        assert!(human_only(&source));
    }
}
