//! Matrix, through the client interface of the homeserver the person names: an account of its own
//! for Consilium, in a room with the person and nobody else. Only a room without end-to-end
//! encryption works: that needs a large library of its own. An encrypted room is refused in plain
//! words and never read halfway.

use super::http::{part, Failure, Service};
use super::{Inbound, Link};
use serde_json::{json, Value};
use std::time::Duration;

const HOLD_MS: u64 = 25_000;
const LIMIT: Duration = Duration::from_secs(20);

/// A person's full name on Matrix, such as @ada:example.org.
pub(super) fn is_user(text: &str) -> bool {
    text.len() <= 255 && text.strip_prefix('@').and_then(|rest| rest.split_once(':')).is_some_and(|(name, server)| {
        !name.is_empty() && !server.is_empty() && !text.chars().any(|c| c.is_whitespace() || c.is_control())
    })
}

pub(super) async fn sign_in(service: &Service) -> Result<(String, String), Failure> {
    let me = service.ask(reqwest::Method::GET, "/_matrix/client/v3/account/whoami", &[], None, LIMIT).await?;
    match me["user_id"].as_str().filter(|id| is_user(id)) {
        Some(id) => Ok((id.to_owned(), id.to_owned())),
        None => Err(Failure::Refused("The homeserver did not say whose token this is.".into())),
    }
}

/// Whether the room holds the person and the bot's own account and nobody else.
async fn only_us(service: &Service, link: &Link, room: &str) -> Result<bool, Failure> {
    let found = service.ask(reqwest::Method::GET, &format!("/_matrix/client/v3/rooms/{}/joined_members", part(room)), &[], None, LIMIT).await?;
    let joined = found["joined"].as_object().ok_or_else(|| Failure::Other("Matrix sent an answer that cannot be read.".into()))?;
    Ok(joined.len() == 2 && joined.contains_key(&link.bot) && joined.contains_key(&link.user))
}

pub(super) async fn poll(service: &Service, link: &Link, pairing: bool, cursor: Option<&str>) -> Result<(Vec<Inbound>, Option<String>), Failure> {
    let filter = json!({
        "presence": { "types": [] }, "account_data": { "types": [] },
        "room": { "account_data": { "types": [] }, "ephemeral": { "types": [] }, "state": { "types": [] },
            "timeline": { "limit": 50, "types": ["m.room.message", "m.room.encrypted"] } },
    });
    let mut query = vec![("filter", filter.to_string()), ("timeout", if cursor.is_some() { HOLD_MS } else { 0 }.to_string())];
    if let Some(since) = cursor {
        query.push(("since", since.to_owned()));
    }
    let answer = service.ask(reqwest::Method::GET, "/_matrix/client/v3/sync", &query, None, Duration::from_millis(HOLD_MS + 15_000)).await?;
    let next = answer["next_batch"].as_str().map(str::to_owned).ok_or_else(|| Failure::Other("Matrix sent an answer that cannot be read.".into()))?;
    // Only the person who is being paired can bring the bot into a room.
    if pairing {
        for (room, invite) in answer["rooms"]["invite"].as_object().into_iter().flatten() {
            let theirs = invite["invite_state"]["events"].as_array().is_some_and(|events| events.iter().any(|event| {
                event["type"] == "m.room.member" && event["state_key"] == link.bot && event["content"]["membership"] == "invite" && event["sender"] == link.user
            }));
            if theirs {
                service.ask(reqwest::Method::POST, &format!("/_matrix/client/v3/rooms/{}/join", part(room)), &[], Some(json!({})), LIMIT).await?;
            }
        }
    }
    let mut messages = Vec::new();
    // The first look only finds out where now is: what was said before is not answered.
    if cursor.is_some() {
        for (room, joined) in answer["rooms"]["join"].as_object().into_iter().flatten() {
            for event in joined["timeline"]["events"].as_array().into_iter().flatten() {
                messages.extend(read(room, event));
            }
        }
    }
    Ok((messages, Some(next)))
}

fn read(room: &str, event: &Value) -> Option<Inbound> {
    let content = &event["content"];
    let text = content["body"].as_str();
    let problem = if event["type"] == "m.room.encrypted" { Some("encrypted") }
        else if content["m.relates_to"]["rel_type"] == "m.replace" { Some("edited") }
        else if content["msgtype"] != "m.text" || text.is_none() { Some("not text") }
        else { None };
    let user = event["sender"].as_str()?;
    Some(Inbound {
        id: event["event_id"].as_str()?.to_owned(),
        user: user.to_owned(),
        user_name: user.to_owned(),
        chat: room.to_owned(),
        sent_ms: event["origin_server_ts"].as_u64()?,
        text: text.unwrap_or_default().to_owned(),
        problem,
    })
}

/// Before every message: a room can gain a reader at any time.
pub(super) async fn send(service: &Service, link: &Link, text: &str) -> Result<(), Failure> {
    if !only_us(service, link, &link.chat).await? {
        return Err(Failure::Refused("The Matrix room does not hold you and the bot alone, so nothing is sent there. Remove the others, or connect again with a new room.".into()));
    }
    let once = uuid::Uuid::new_v4().simple().to_string();
    service.ask(reqwest::Method::PUT, &format!("/_matrix/client/v3/rooms/{}/send/m.room.message/{once}", part(&link.chat)), &[],
        Some(json!({ "msgtype": "m.text", "body": text })), Duration::from_secs(30)).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_on_matrix_has_a_server() {
        assert!(is_user("@ada:example.org") && is_user("@ada:example.org:8448"));
        assert!(!is_user("ada:example.org") && !is_user("@ada") && !is_user("@:example.org") && !is_user("@a b:example.org"));
    }
}
