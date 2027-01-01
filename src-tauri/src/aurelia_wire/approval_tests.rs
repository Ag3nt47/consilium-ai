use super::approval::approved_until;
use super::result::appointment_reply;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

pub(super) fn timestamp(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &Rfc3339).expect("fixture timestamp")
}

// Wire Bus v1 fixtures from Aurelia a550a634f03e8af5f878e5b887a7e73f0b70f7d8.
pub(super) fn exchange() -> (Value, Value, Value) {
    let request = include_str!("../../tests/fixtures/aurelia_wire/context-share-request.json");
    let decision = include_str!("../../tests/fixtures/aurelia_wire/context-share-approved.json");
    let delivery = include_str!("../../tests/fixtures/aurelia_wire/context-share-delivery.json");
    (
        serde_json::from_str(request).expect("request fixture"),
        serde_json::from_str(decision).expect("decision fixture"),
        serde_json::from_str(delivery).expect("delivery fixture"),
    )
}

#[test]
fn accepts_aurelia_fixture_and_uses_the_earliest_deadline() {
    let (request, decision, mut delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");
    let deadline = timestamp("2026-12-16T15:01:10Z");
    assert_eq!(
        approved_until(&request, &decision, &delivery, now),
        Some(deadline)
    );
    assert_eq!(
        approved_until(&request, &decision, &delivery, deadline),
        None
    );

    delivery["expires_at"] = json!("2026-12-16T15:00:45Z");
    assert_eq!(
        approved_until(&request, &decision, &delivery, now),
        Some(timestamp("2026-12-16T15:00:45Z"))
    );
}

#[test]
fn rejects_denied_or_out_of_scope_delivery() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");

    let mut denied = decision.clone();
    denied["payload"]["decision"] = json!("denied");
    assert_eq!(approved_until(&request, &denied, &delivery, now), None);

    let mut elevated = decision;
    elevated["payload"]["approved_scopes"] = json!(["READ_WINDOW", "EXECUTE_OS_ACTION"]);
    assert_eq!(approved_until(&request, &elevated, &delivery, now), None);
}

#[test]
fn rejects_stale_context_and_delivery_bound_to_another_grant() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");

    for (field, replacement) in [
        ("context_revision", json!(8)),
        ("context_sha256", json!("fedcba9876543210".repeat(4))),
        ("grant_id", json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")),
    ] {
        let mut changed = delivery.clone();
        changed["payload"][field] = replacement;
        assert_eq!(
            approved_until(&request, &decision, &changed, now),
            None,
            "{field}"
        );
    }
}

#[test]
fn rejects_malformed_request_descriptors_and_scopes() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");

    for (field, replacement) in [
        ("classification", json!("unknown")),
        ("purpose", json!("x".repeat(241))),
        ("captured_content", json!("synthetic text")),
        ("requested_scopes", json!(["READ_WINDOW", "READ_WINDOW"])),
        ("requested_scopes", json!(["READ_WINDOW", "UNKNOWN"])),
        ("descriptor", json!({"content_kind": "window-entities"})),
    ] {
        let mut changed = request.clone();
        changed["payload"][field] = replacement;
        assert!(
            approved_until(&changed, &decision, &delivery, now).is_none(),
            "{field}"
        );
    }

    let mut changed = request.clone();
    changed["payload"]
        .as_object_mut()
        .unwrap()
        .remove("descriptor");
    assert!(approved_until(&changed, &decision, &delivery, now).is_none());

    let mut narrower_approval = request;
    narrower_approval["payload"]["requested_scopes"] = json!(["READ_WINDOW", "READ_FOCUS"]);
    assert!(approved_until(&narrower_approval, &decision, &delivery, now).is_some());
}

#[test]
fn rejects_malformed_envelopes_and_duplicate_keys() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");

    for (field, replacement) in [
        ("idempotency_key", json!("short")),
        ("idempotency_key", json!("invalid key")),
        ("idempotency_key", request["idempotency_key"].clone()),
        ("correlation_id", json!("aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa")),
        ("extra", json!(true)),
    ] {
        let mut changed = delivery.clone();
        changed[field] = replacement;
        assert!(
            approved_until(&request, &decision, &changed, now).is_none(),
            "{field}"
        );
    }

    let mut changed = delivery;
    changed["destination"]["instance_id"] = json!("invalid instance");
    assert!(approved_until(&request, &decision, &changed, now).is_none());
}

#[test]
fn rejects_bad_snapshot_and_incompatible_approval_or_content_fields() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");

    for (field, replacement) in [
        ("context_revision", json!(0)),
        ("context_sha256", json!("AB".repeat(32))),
    ] {
        let [request, decision, delivery] = [&request, &decision, &delivery].map(|message| {
            let mut changed = message.clone();
            changed["payload"][field] = replacement.clone();
            changed
        });
        assert!(
            approved_until(&request, &decision, &delivery, now).is_none(),
            "{field}"
        );
    }

    let mut contradictory = decision.clone();
    contradictory["payload"]["denial_code"] = json!("human_denied");
    assert!(approved_until(&request, &contradictory, &delivery, now).is_none());

    let mut changed = delivery;
    changed["payload"]["content"]["extra"] = json!("synthetic text");
    assert!(approved_until(&request, &decision, &changed, now).is_none());
}

#[test]
fn reply_returns_to_the_requesting_hud() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");
    let reply =
        appointment_reply(&request, &decision, &delivery, now).expect("approved appointment reply");

    assert_eq!(reply["message_type"], "aurelia.context.result");
    assert_eq!(reply["source"], delivery["destination"]);
    assert_eq!(reply["destination"], request["source"]);
    assert_eq!(reply["causation_id"], delivery["message_id"]);
    assert_eq!(reply["correlation_id"], request["correlation_id"]);
    assert_eq!(reply["sent_at"], "2026-12-16T15:00:13Z");
    assert_eq!(reply["expires_at"], "2026-12-16T15:01:10Z");

    for field in [
        "request_message_id",
        "grant_id",
        "context_id",
        "context_revision",
        "context_sha256",
    ] {
        assert_eq!(
            reply["payload"][field], delivery["payload"][field],
            "{field}"
        );
    }
    assert_eq!(reply["payload"]["status"], "complete");
    let result = &reply["payload"]["result"];
    assert_eq!(result["schema_id"], "aurelia.result.cards.v1");
    assert_eq!(result["cards"].as_array().expect("cards").len(), 3);
    assert_eq!(result["proposals"], json!([]));
}

#[test]
fn reply_rejects_an_invalid_appointment_timestamp() {
    let (mut request, mut decision, mut delivery) = exchange();
    let content = &mut delivery["payload"]["content"];
    content["data"]["entities"][0]["starts_at"] = json!("tomorrow");
    content.sort_all_objects();
    // The fixture uses only ASCII object keys and supports JCS with compact JSON.
    let hash = Sha256::digest(content.to_string());
    let digest: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    for message in [&mut request, &mut decision, &mut delivery] {
        message["payload"]["context_sha256"] = json!(&digest);
    }

    let now = timestamp("2026-12-16T15:00:13Z");
    assert!(approved_until(&request, &decision, &delivery, now).is_some());
    assert!(super::digest::matches_delivery(&delivery));
    assert!(appointment_reply(&request, &decision, &delivery, now).is_none());
}

#[test]
fn rejects_edited_appointment_under_original_approval() {
    let (request, decision, mut delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");
    let reply = super::result::appointment_reply;
    assert!(reply(&request, &decision, &delivery, now).is_some());

    let starts_at = delivery
        .pointer_mut("/payload/content/data/entities/0/starts_at")
        .expect("fixture appointment start");
    let shifted =
        timestamp(starts_at.as_str().expect("start timestamp")) - time::Duration::seconds(1);
    *starts_at = serde_json::json!(shifted
        .format(&time::format_description::well_known::Rfc3339)
        .expect("valid edited timestamp"));

    assert!(reply(&request, &decision, &delivery, now).is_none());
}

#[test]
fn appointment_approval_requires_the_window_entities_descriptor() {
    let (request, decision, delivery) = exchange();
    let now = timestamp("2026-12-16T15:00:13Z");
    for kind in ["selection", "semantic-target"] {
        let mut wrong = request.clone();
        wrong["payload"]["descriptor"]["content_kind"] = json!(kind);
        assert!(appointment_reply(&wrong, &decision, &delivery, now).is_none());
    }
}
