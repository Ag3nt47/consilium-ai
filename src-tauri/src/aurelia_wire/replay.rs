use super::{approval::timestamp, result::appointment_reply};
use serde_json::Value;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

const MAX_ACTIVE_RECEIPTS: usize = 128;

struct Receipt {
    message_ids: [Uuid; 3],
    idempotency_keys: [[u8; 32]; 3],
    grant_id: Uuid,
    fingerprint: [u8; 32],
    request_expires_at: OffsetDateTime,
    reply_sent_at: OffsetDateTime,
    reply_expires_at: OffsetDateTime,
    // Reconstruct retries from the freshly validated delivery. No person, place,
    // appointment time or raw idempotency key is retained between frames.
    reply_id: Uuid,
    card_ids: [Uuid; 3],
}

#[derive(Default)]
pub(super) struct ReplyCache {
    receipts: Vec<Receipt>,
}

impl ReplyCache {
    /// The authenticated endpoint uses one cache for its lifetime and serializes calls.
    pub(super) fn receive(
        &mut self,
        request: &Value,
        decision: &Value,
        delivery: &Value,
        now: OffsetDateTime,
    ) -> Option<Value> {
        if !super::digest::matches_delivery(delivery) {
            return None;
        }
        self.receipts
            .retain(|receipt| now < receipt.request_expires_at);

        let message_id =
            |message: &Value| Uuid::parse_str(message.get("message_id")?.as_str()?).ok();
        let message_ids = [
            message_id(request)?,
            message_id(decision)?,
            message_id(delivery)?,
        ];
        let idempotency_keys = [
            request.get("idempotency_key")?.as_str()?,
            decision.get("idempotency_key")?.as_str()?,
            delivery.get("idempotency_key")?.as_str()?,
        ]
        .map(|key| <[u8; 32]>::from(Sha256::digest(key.as_bytes())));
        let grant_id = Uuid::parse_str(delivery.pointer("/payload/grant_id")?.as_str()?).ok()?;
        let digest = Sha256::digest(serde_json::to_vec(&[request, decision, delivery]).ok()?);
        let mut fingerprint = [0; 32];
        fingerprint.copy_from_slice(&digest);

        if let Some(receipt) = self.receipts.iter().find(|receipt| {
            receipt.grant_id == grant_id
                || receipt
                    .message_ids
                    .iter()
                    .any(|id| message_ids.contains(id))
                || receipt
                    .idempotency_keys
                    .iter()
                    .any(|key| idempotency_keys.contains(key))
        }) {
            if receipt.fingerprint != fingerprint
                || now < receipt.reply_sent_at
                || now >= receipt.reply_expires_at
            {
                return None;
            }
            let mut reply = appointment_reply(request, decision, delivery, receipt.reply_sent_at)?;
            reply["message_id"] = Value::String(receipt.reply_id.to_string());
            let cards = reply.pointer_mut("/payload/result/cards")?.as_array_mut()?;
            if cards.len() != receipt.card_ids.len() {
                return None;
            }
            for (card, id) in cards.iter_mut().zip(receipt.card_ids) {
                card["card_id"] = Value::String(id.to_string());
            }
            return Some(reply);
        }

        if self.receipts.len() >= MAX_ACTIVE_RECEIPTS {
            return None;
        }

        let reply = appointment_reply(request, decision, delivery, now)?;
        let [calendar, map, contact] = reply
            .pointer("/payload/result/cards")?
            .as_array()?
            .as_slice()
        else {
            return None;
        };
        let card_id = |card: &Value| Uuid::parse_str(card.get("card_id")?.as_str()?).ok();
        self.receipts.push(Receipt {
            message_ids,
            idempotency_keys,
            grant_id,
            fingerprint,
            request_expires_at: timestamp(request, "expires_at")?,
            reply_sent_at: now,
            reply_expires_at: timestamp(&reply, "expires_at")?,
            reply_id: message_id(&reply)?,
            card_ids: [card_id(calendar)?, card_id(map)?, card_id(contact)?],
        });
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::super::approval_tests::{exchange, timestamp as at};
    use super::*;
    use serde_json::json;

    #[test]
    fn exact_retry_returns_the_original_result_and_cards() {
        let (request, decision, delivery) = exchange();
        let mut cache = ReplyCache::default();
        let first = cache
            .receive(&request, &decision, &delivery, at("2026-12-16T15:00:13Z"))
            .expect("initial approved delivery");

        assert_eq!(
            cache.receive(&request, &decision, &delivery, at("2026-12-16T15:00:14Z")),
            Some(first)
        );
        assert!(cache
            .receive(&request, &decision, &delivery, at("2026-12-16T15:01:10Z"))
            .is_none());
    }

    #[test]
    fn original_grant_stays_bound_after_the_reply_expires() {
        let (request, decision, mut delivery) = exchange();
        delivery["expires_at"] = json!("2026-12-16T15:00:20Z");
        let mut cache = ReplyCache::default();
        let now = at("2026-12-16T15:00:13Z");
        assert!(cache.receive(&request, &decision, &delivery, now).is_some());

        let mut changed = delivery.clone();
        changed["payload"]["content"]["data"]["entities"][0]["place"] = json!("Town Hall");
        assert!(cache.receive(&request, &decision, &changed, now).is_none());

        changed["message_id"] = json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        changed["idempotency_key"] = json!("new-delivery");
        changed["expires_at"] = json!("2026-12-16T15:00:45Z");
        let later = at("2026-12-16T15:00:21Z");
        // A second delivery carries the same approved content under a new delivery identity.
        changed["payload"]["content"] = delivery["payload"]["content"].clone();
        changed["message_id"] = serde_json::json!("d373eece-5aad-4466-9f2b-63c7f97dd89c");
        changed["idempotency_key"] = serde_json::json!("consilium-delivery-replay-regression");
        assert_ne!(changed["message_id"], delivery["message_id"]);
        assert!(appointment_reply(&request, &decision, &changed, later).is_some());
        assert!(cache
            .receive(&request, &decision, &changed, later)
            .is_none());
    }
}
