//! Telegram, through its Bot API: a bot the person made with BotFather, asked for new messages
//! with a request that waits (`getUpdates`). Only a private chat counts, never a group.

use super::http::{Failure, Service};
use super::{Inbound, Link};
use serde_json::{json, Value};
use std::time::Duration;

pub(super) const BASE: &str = "https://api.telegram.org";
/// How long Telegram holds a request open while there is nothing new.
const HOLD: u64 = 25;

fn path(service: &Service, method: &str) -> String {
    format!("/bot{}/{method}", service.token.as_str())
}

async fn call(service: &Service, method: &str, body: Value, limit: Duration) -> Result<Value, Failure> {
    let mut answer = service.ask(reqwest::Method::POST, &path(service, method), &[], Some(body), limit).await?;
    if answer["ok"] != true {
        return Err(Failure::Other("Telegram did not do it.".into()));
    }
    Ok(answer["result"].take())
}

/// The bot's id and name. A token has the form 123456:letters, and it goes into the address.
pub(super) async fn sign_in(service: &Service) -> Result<(String, String), Failure> {
    let token = service.token.as_str();
    if !token.split_once(':').is_some_and(|(id, rest)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
        && rest.len() >= 20 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')) {
        return Err(Failure::Refused("That is not a bot token. BotFather gives one like 123456789:letters-and-digits.".into()));
    }
    let me = call(service, "getMe", json!({}), Duration::from_secs(20)).await?;
    match (me["id"].as_i64(), me["is_bot"].as_bool()) {
        (Some(id), Some(true)) => Ok((id.to_string(), format!("@{}", me["username"].as_str().unwrap_or("bot")))),
        _ => Err(Failure::Refused("Telegram did not say which bot this token belongs to.".into())),
    }
}

pub(super) async fn poll(service: &Service, cursor: Option<&str>) -> Result<(Vec<Inbound>, Option<String>), Failure> {
    let offset = cursor.and_then(|cursor| cursor.parse::<i64>().ok());
    let mut body = json!({ "timeout": HOLD, "limit": 50, "allowed_updates": ["message"] });
    if let Some(offset) = offset {
        body["offset"] = offset.into();
    }
    let updates = call(service, "getUpdates", body, Duration::from_secs(HOLD + 15)).await?;
    let updates = updates.as_array().ok_or_else(|| Failure::Other("Telegram sent an answer that cannot be read.".into()))?;
    let next = updates.iter().filter_map(|update| update["update_id"].as_i64()).max().map(|id| (id + 1).to_string());
    Ok((updates.iter().filter_map(read).collect(), next))
}

fn read(update: &Value) -> Option<Inbound> {
    let message = update.get("message")?;
    let from = &message["from"];
    if message["chat"]["type"] != "private" || from["is_bot"] != false {
        return None;
    }
    let forwarded = ["forward_origin", "forward_from", "forward_date", "forward_sender_name", "via_bot"].iter().any(|field| message.get(*field).is_some());
    let text = message["text"].as_str();
    Some(Inbound {
        // Telegram counts the messages of each chat on their own.
        id: format!("{}/{}", message["chat"]["id"].as_i64()?, message["message_id"].as_i64()?),
        user: from["id"].as_i64()?.to_string(),
        user_name: from["username"].as_str().map(|name| format!("@{name}")).or_else(|| from["first_name"].as_str().map(str::to_owned)).unwrap_or_default(),
        chat: message["chat"]["id"].as_i64()?.to_string(),
        sent_ms: message["date"].as_u64()?.saturating_mul(1_000),
        text: text.unwrap_or_default().to_owned(),
        problem: if forwarded { Some("forwarded") } else if text.is_none() { Some("not text") } else { None },
    })
}

pub(super) async fn send(service: &Service, link: &Link, text: &str) -> Result<(), Failure> {
    // No parse_mode: nothing an AI wrote turns into a link or formatting. No preview: Telegram
    // would fetch addresses out of the conversation.
    let chat: i64 = link.chat.parse().map_err(|_| Failure::Refused("The paired chat is not one of Telegram's. Connect again.".into()))?;
    call(service, "sendMessage", json!({ "chat_id": chat, "text": text, "link_preview_options": { "is_disabled": true } }), Duration::from_secs(30)).await.map(|_| ())
}
