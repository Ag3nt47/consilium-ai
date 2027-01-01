use super::same_snapshot;
use serde_json::Value;
use time::{format_description::well_known::Rfc3339, Duration, OffsetDateTime};
use uuid::Uuid;

const ENVELOPE_FIELDS: &[&str] = &[
    "wire_version",
    "message_type",
    "message_id",
    "correlation_id",
    "source",
    "destination",
    "sent_at",
    "expires_at",
    "idempotency_key",
    "payload",
];

const REQUEST_FIELDS: &[&str] = &[
    "context_id",
    "context_revision",
    "captured_at",
    "context_sha256",
    "classification",
    "provider_id",
    "requested_scopes",
    "purpose",
    "descriptor",
];

const APPROVAL_FIELDS: &[&str] = &[
    "request_message_id",
    "context_id",
    "context_revision",
    "context_sha256",
    "provider_id",
    "decision",
    "decided_at",
    "decided_by",
    "grant_id",
    "approved_scopes",
    "valid_until",
];

const DELIVERY_FIELDS: &[&str] = &[
    "request_message_id",
    "grant_id",
    "context_id",
    "context_revision",
    "captured_at",
    "context_sha256",
    "provider_id",
    "content",
];

fn has_fields(value: &Value, required: &[&str], optional: &[&str]) -> bool {
    value.as_object().is_some_and(|fields| {
        required.iter().all(|key| fields.contains_key(*key))
            && fields
                .keys()
                .all(|key| required.contains(&key.as_str()) || optional.contains(&key.as_str()))
    })
}

fn valid_identifier(value: &str, minimum: usize) -> bool {
    (minimum..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}

fn bounded_text(value: &Value, min: usize, max: usize) -> bool {
    value
        .as_str()
        .is_some_and(|text| (min..=max).contains(&text.chars().count()))
}

fn valid_request(requested: &Value, scopes: &[Value]) -> bool {
    const SCOPES: &[&str] = &[
        "READ_HOVER",
        "READ_WINDOW",
        "READ_FOCUS",
        "SPAWN_OVERLAY",
        "UPDATE_PANEL",
        "EXECUTE_OS_ACTION",
    ];

    let descriptor = &requested["descriptor"];
    has_fields(requested, REQUEST_FIELDS, &[])
        && matches!(
            requested["classification"].as_str(),
            Some("public" | "private" | "sensitive")
        )
        && bounded_text(&requested["purpose"], 1, 240)
        && has_fields(
            descriptor,
            &["source_app", "content_kind", "byte_length"],
            &["summary"],
        )
        && bounded_text(&descriptor["source_app"], 1, 120)
        && matches!(
            descriptor["content_kind"].as_str(),
            Some("semantic-target" | "window-entities" | "selection")
        )
        && descriptor["byte_length"].as_u64().is_some()
        && descriptor
            .get("summary")
            .is_none_or(|summary| bounded_text(summary, 0, 160))
        && (1..=SCOPES.len()).contains(&scopes.len())
        && scopes.iter().enumerate().all(|(index, scope)| {
            scope.as_str().is_some_and(|scope| SCOPES.contains(&scope))
                && !scopes[..index].contains(scope)
        })
}

#[derive(PartialEq, Eq)]
struct Endpoint<'a> {
    client: &'a str,
    instance: &'a str,
}

impl<'a> Endpoint<'a> {
    fn parse(value: &'a Value) -> Option<Self> {
        let client = value.get("client_id")?.as_str()?;
        let instance = value.get("instance_id")?.as_str()?;
        if !has_fields(value, &["client_id", "instance_id"], &[]) || !valid_identifier(instance, 1)
        {
            return None;
        }
        Some(Self { client, instance })
    }
}

struct Envelope<'a> {
    id: Uuid,
    correlation: Uuid,
    cause: Option<Uuid>,
    idempotency_key: &'a str,
    source: Endpoint<'a>,
    destination: Endpoint<'a>,
    sent: OffsetDateTime,
    expires: OffsetDateTime,
    payload: &'a Value,
}

impl<'a> Envelope<'a> {
    fn parse(value: &'a Value, kind: &str, now: OffsetDateTime) -> Option<Self> {
        let idempotency_key = value.get("idempotency_key")?.as_str()?;
        if !has_fields(value, ENVELOPE_FIELDS, &["causation_id"])
            || value.get("wire_version")?.as_str()? != "1.0"
            || value.get("message_type")?.as_str()? != kind
            || !valid_identifier(idempotency_key, 8)
        {
            return None;
        }

        let cause = match value.get("causation_id") {
            Some(_) => Some(message_id(value, "causation_id")?),
            None => None,
        };
        let sent = timestamp(value, "sent_at")?;
        let expires = timestamp(value, "expires_at")?;
        if sent > now || now >= expires {
            return None;
        }

        Some(Self {
            id: message_id(value, "message_id")?,
            correlation: message_id(value, "correlation_id")?,
            cause,
            idempotency_key,
            source: Endpoint::parse(value.get("source")?)?,
            destination: Endpoint::parse(value.get("destination")?)?,
            sent,
            expires,
            payload: value.get("payload")?,
        })
    }
}

pub(super) fn timestamp(value: &Value, field: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value.get(field)?.as_str()?, &Rfc3339).ok()
}

pub(super) fn message_id(value: &Value, field: &str) -> Option<Uuid> {
    let id = value.get(field)?.as_str()?;
    // The v1 UUID format uses hyphenated IDs and permits the UUID URN form.
    if !matches!(id.len(), 36 | 45) {
        return None;
    }
    Uuid::try_parse(id).ok()
}

/// Returns the last time a result may be sent for an approved delivery.
/// The caller must authenticate the local Aurelia sender before trusting its decision.
pub(super) fn approved_until(
    request_message: &Value,
    decision_message: &Value,
    delivery_message: &Value,
    now: OffsetDateTime,
) -> Option<OffsetDateTime> {
    let request = Envelope::parse(request_message, "aurelia.context.share.request", now)?;
    let decision = Envelope::parse(decision_message, "aurelia.context.share.decision", now)?;
    let delivery = Envelope::parse(delivery_message, "aurelia.context.share.delivery", now)?;

    if request.source.client != "aurelia-hud"
        || request.destination.client != "aurelia-approval"
        || decision.source != request.destination
        || decision.destination.client != "aurelia-wire"
        || delivery.source != decision.destination
        || delivery.destination.client != "consilium"
        || request.correlation != decision.correlation
        || request.correlation != delivery.correlation
        || request.id == decision.id
        || request.id == delivery.id
        || decision.id == delivery.id
        || request.idempotency_key == decision.idempotency_key
        || request.idempotency_key == delivery.idempotency_key
        || decision.idempotency_key == delivery.idempotency_key
        || decision.cause != Some(request.id)
        || delivery.cause != Some(decision.id)
    {
        return None;
    }

    let requested = request.payload;
    let approved = decision.payload;
    let delivered = delivery.payload;
    let requested_scopes = requested.get("requested_scopes")?.as_array()?;
    let content = delivered.get("content")?;
    if !valid_request(requested, requested_scopes)
        || !has_fields(approved, APPROVAL_FIELDS, &[])
        || !has_fields(delivered, DELIVERY_FIELDS, &[])
        || !has_fields(content, &["schema_id", "untrusted", "data"], &[])
        || content["schema_id"].as_str() != Some("aurelia.context.window-entities.v1")
        || content["untrusted"].as_bool() != Some(true)
        || !content["data"].is_object()
        || approved.get("decision")?.as_str()? != "approved"
        || approved.get("decided_by")?.as_str()? != "human"
        || message_id(approved, "request_message_id")? != request.id
        || message_id(delivered, "request_message_id")? != request.id
        || message_id(approved, "grant_id")? != message_id(delivered, "grant_id")?
        || !same_snapshot(requested, approved)
        || !same_snapshot(approved, delivered)
        || [requested, approved, delivered]
            .iter()
            .any(|payload| payload.get("provider_id").and_then(Value::as_str) != Some("consilium"))
    {
        return None;
    }

    let [scope] = approved.get("approved_scopes")?.as_array()?.as_slice() else {
        return None;
    };
    if scope.as_str()? != "READ_WINDOW" || !requested_scopes.contains(scope) {
        return None;
    }

    let captured = timestamp(requested, "captured_at")?;
    let decided = timestamp(approved, "decided_at")?;
    let grant_expires = timestamp(approved, "valid_until")?;
    if captured != timestamp(delivered, "captured_at")?
        || captured > request.sent
        || request.sent > decided
        || decided > decision.sent
        || decision.sent > delivery.sent
        || now >= grant_expires
        || request.expires - request.sent > Duration::seconds(120)
        || grant_expires > request.expires
        || grant_expires - decided > Duration::seconds(120)
    {
        return None;
    }

    Some(grant_expires.min(decision.expires).min(delivery.expires))
}
