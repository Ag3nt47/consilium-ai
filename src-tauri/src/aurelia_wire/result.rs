use super::{appointment_card_result, approval::approved_until};
use serde_json::{json, Value};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use uuid::Uuid;

/// Builds the reply for an exchange received from the authenticated Aurelia sender.
pub(super) fn appointment_reply(
    request: &Value,
    decision: &Value,
    delivery: &Value,
    now: OffsetDateTime,
) -> Option<Value> {
    if !super::digest::matches_delivery(delivery) {
        return None;
    }
    let deadline = approved_until(request, decision, delivery, now)?;
    let payload = delivery.get("payload")?;
    let content = payload.get("content")?;
    let result = appointment_card_result(content)?;
    let starts_at = content.pointer("/data/entities/0/starts_at")?.as_str()?;
    OffsetDateTime::parse(starts_at, &Rfc3339).ok()?;

    let delivery_id = delivery.get("message_id")?.as_str()?;
    Some(json!({
        "wire_version": "1.0",
        "message_type": "aurelia.context.result",
        "message_id": Uuid::new_v4().to_string(),
        "correlation_id": delivery["correlation_id"],
        "causation_id": delivery_id,
        "idempotency_key": format!("consilium-result-{delivery_id}"),
        "source": {
            "client_id": "consilium",
            "instance_id": delivery["destination"]["instance_id"]
        },
        "destination": {
            "client_id": "aurelia-hud",
            "instance_id": request["source"]["instance_id"]
        },
        "sent_at": now.format(&Rfc3339).ok()?,
        "expires_at": deadline.format(&Rfc3339).ok()?,
        "payload": {
            "request_message_id": payload["request_message_id"],
            "grant_id": payload["grant_id"],
            "context_id": payload["context_id"],
            "context_revision": payload["context_revision"],
            "context_sha256": payload["context_sha256"],
            "status": "complete",
            "result": result
        }
    }))
}
