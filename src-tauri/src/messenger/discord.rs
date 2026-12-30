//! Discord, through its web interface: a bot the person made, in a direct message with that person
//! only. New messages are asked for every few seconds. Discord's live connection would need a
//! WebSocket library, and a wait of a few seconds is what is given up without one.

use super::http::{part, Failure, Service};
use super::{Inbound, Link};
use serde_json::{json, Value};
use std::time::Duration;

pub(super) const BASE: &str = "https://discord.com/api/v10";
const EVERY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });
/// The first moment of Discord's ids, which hold the time they were made.
const EPOCH_MS: u64 = 1_420_070_400_000;
const LIMIT: Duration = Duration::from_secs(20);
const SUPPRESS_EMBEDS: u64 = 4;

fn time_of(id: &str) -> Option<u64> {
    Some((id.parse::<u64>().ok()? >> 22) + EPOCH_MS)
}

pub(super) fn id_at(ms: u64) -> String {
    (ms.saturating_sub(EPOCH_MS) << 22).to_string()
}

pub(super) fn is_id(text: &str) -> bool {
    (15..=20).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

pub(super) async fn sign_in(service: &Service) -> Result<(String, String), Failure> {
    let me = service.ask(reqwest::Method::GET, "/users/@me", &[], None, LIMIT).await?;
    match (me["id"].as_str(), me["bot"].as_bool()) {
        (Some(id), Some(true)) if is_id(id) => Ok((id.to_owned(), me["username"].as_str().unwrap_or("bot").to_owned())),
        _ => Err(Failure::Refused("This token does not belong to a bot. Never use the token of your own account.".into())),
    }
}

/// The direct message channel with the person. Discord allows it only to a bot that shares a
/// server with them.
pub(super) async fn chat_with(service: &Service, person: &str) -> Result<String, Failure> {
    let channel = service.ask(reqwest::Method::POST, "/users/@me/channels", &[], Some(json!({ "recipient_id": person })), LIMIT).await?;
    let only_them = channel["recipients"].as_array().is_some_and(|people| people.len() == 1 && people[0]["id"] == person);
    match channel["id"].as_str().filter(|id| is_id(id)) {
        Some(id) if channel["type"] == 1 && only_them => Ok(id.to_owned()),
        _ => Err(Failure::Refused("Discord did not open a direct message with that person.".into())),
    }
}

/// Looks at one channel. The first look goes two minutes back, for clocks that differ.
pub(super) async fn poll(service: &Service, channel: &str, cursor: Option<&str>) -> Result<(Vec<Inbound>, Option<String>), Failure> {
    tokio::time::sleep(EVERY).await;
    let after = cursor.filter(|cursor| is_id(cursor)).map_or_else(|| id_at(crate::store::now_ms().saturating_sub(120_000)), str::to_owned);
    let query = [("limit", "50".to_owned()), ("after", after.clone())];
    let found = service.ask(reqwest::Method::GET, &format!("/channels/{}/messages", part(channel)), &query, None, LIMIT).await?;
    let mut messages: Vec<&Value> = found.as_array().ok_or_else(|| Failure::Other("Discord sent an answer that cannot be read.".into()))?.iter()
        .filter(|message| message["id"].as_str().is_some_and(is_id)).collect();
    // Newest first is how Discord lists them.
    messages.sort_by_key(|message| message["id"].as_str().and_then(|id| id.parse::<u64>().ok()));
    let next = messages.last().and_then(|message| message["id"].as_str()).map_or(after, str::to_owned);
    Ok((messages.into_iter().filter_map(|message| read(channel, message)).collect(), Some(next)))
}

fn read(channel: &str, message: &Value) -> Option<Inbound> {
    let author = &message["author"];
    if author["bot"] == true || message.get("webhook_id").is_some() {
        return None;
    }
    let id = message["id"].as_str()?;
    // 0 is a message, 19 a reply to one. The others are Discord's own notices.
    let ordinary = matches!(message["type"].as_u64(), Some(0 | 19));
    let forwarded = message.get("message_snapshots").is_some() || message["message_reference"]["type"] == 1;
    let edited = message["edited_timestamp"].is_string();
    let text = message["content"].as_str().unwrap_or_default();
    Some(Inbound {
        id: id.to_owned(),
        user: author["id"].as_str()?.to_owned(),
        user_name: author["global_name"].as_str().or(author["username"].as_str()).unwrap_or_default().to_owned(),
        chat: channel.to_owned(),
        sent_ms: time_of(id)?,
        text: text.to_owned(),
        problem: if forwarded { Some("forwarded") } else if edited { Some("edited") } else if !ordinary || text.is_empty() { Some("not text") } else { None },
    })
}

pub(super) async fn send(service: &Service, link: &Link, text: &str) -> Result<(), Failure> {
    let body = json!({ "content": text, "flags": SUPPRESS_EMBEDS, "allowed_mentions": { "parse": [] } });
    service.ask(reqwest::Method::POST, &format!("/channels/{}/messages", part(&link.chat)), &[], Some(body), LIMIT).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_holds_the_time_it_was_made() {
        // The example of Discord's own documentation.
        assert_eq!(time_of("175928847299117063"), Some(1_462_015_105_796));
        assert_eq!(time_of(&id_at(1_700_000_000_123)), Some(1_700_000_000_123));
        assert!(is_id("175928847299117063") && !is_id("17592884729911706x") && !is_id("12"));
    }
}
