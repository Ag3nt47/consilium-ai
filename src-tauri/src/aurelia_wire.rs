use serde_json::{json, Value};
use uuid::Uuid;

mod approval;
#[cfg(test)]
mod approval_tests;
mod digest;
mod replay;
mod stdio;

pub fn serve_aurelia_provider_stdio() -> std::io::Result<()> {
    stdio::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        time::OffsetDateTime::now_utc,
    )
}
mod result;

#[derive(PartialEq, Eq)]
struct ContextBinding<'a> {
    id: Uuid,
    revision: u64,
    digest: &'a str,
}

impl<'a> ContextBinding<'a> {
    fn from_payload(payload: &'a Value) -> Option<Self> {
        let digest = payload.get("context_sha256")?.as_str()?;
        let revision = payload.get("context_revision")?.as_u64()?;
        if revision == 0
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return None;
        }

        Some(Self {
            id: approval::message_id(payload, "context_id")?,
            revision,
            digest,
        })
    }
}

/// Checks the delivery against the snapshot bound to the approved grant.
pub(crate) fn same_snapshot(approved: &Value, delivered: &Value) -> bool {
    let Some(approved) = ContextBinding::from_payload(approved) else {
        return false;
    };
    ContextBinding::from_payload(delivered).is_some_and(|delivered| delivered == approved)
}

/// Builds the result payload for the appointment slice after the caller has
/// checked the approval, delivery envelope, and appointment timestamp.
pub(crate) fn appointment_card_result(content: &Value) -> Option<Value> {
    if content.get("schema_id")?.as_str()? != "aurelia.context.window-entities.v1"
        || !content.get("untrusted")?.as_bool()?
    {
        return None;
    }

    let [appointment] = content.get("data")?.get("entities")?.as_array()?.as_slice() else {
        return None;
    };
    if appointment.get("kind")?.as_str()? != "appointment" {
        return None;
    }

    let person = appointment.get("person")?.as_str()?;
    let place = appointment.get("place")?.as_str()?;
    let starts_at = appointment.get("starts_at")?.as_str()?;
    if [person, place, starts_at]
        .iter()
        .any(|text| text.trim().is_empty() || text.chars().any(char::is_control))
    {
        return None;
    }

    Some(json!({
        "schema_id": "aurelia.result.cards.v1",
        "summary": "Prepared three cards for the approved appointment.",
        "cards": [
            {
                "card_id": Uuid::new_v4().to_string(),
                "kind": "calendar",
                "title": "Calendar",
                "data": { "starts_at": starts_at }
            },
            {
                "card_id": Uuid::new_v4().to_string(),
                "kind": "map",
                "title": "Map",
                "data": { "search_text": place }
            },
            {
                "card_id": Uuid::new_v4().to_string(),
                "kind": "contact",
                "title": "Contact",
                "data": { "display_name": person }
            }
        ],
        "proposals": []
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivery_must_match_every_approved_snapshot_field() {
        let approved = json!({
            "context_id": "22222222-2222-4222-8222-222222222222",
            "context_revision": 7,
            "context_sha256": "0123456789abcdef".repeat(4),
        });
        assert!(same_snapshot(&approved, &approved));

        for (field, replacement) in [
            ("context_id", json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")),
            ("context_revision", json!(8)),
            ("context_sha256", json!("fedcba9876543210".repeat(4))),
            ("context_sha256", json!("invalid")),
        ] {
            let mut delivery = approved.clone();
            delivery[field] = replacement;
            assert!(
                !same_snapshot(&approved, &delivery),
                "accepted changed {field}"
            );
        }

        let missing = json!({});
        assert!(!same_snapshot(&missing, &missing));
    }

    #[test]
    fn approved_appointment_yields_only_declarative_cards() {
        let content = json!({
            "schema_id": "aurelia.context.window-entities.v1",
            "untrusted": true,
            "data": {
                "entities": [{
                    "kind": "appointment",
                    "person": "Alex Morgan",
                    "place": "Civic Center",
                    "starts_at": "2026-12-18T17:00:00-07:00"
                }]
            }
        });

        let result = appointment_card_result(&content).expect("valid appointment content");
        let cards = result["cards"].as_array().expect("cards array");
        assert_eq!(cards.len(), 3);
        assert_eq!(
            cards[0]["data"],
            json!({ "starts_at": "2026-12-18T17:00:00-07:00" })
        );
        assert_eq!(cards[1]["data"], json!({ "search_text": "Civic Center" }));
        assert_eq!(cards[2]["data"], json!({ "display_name": "Alex Morgan" }));
        assert_eq!(result["proposals"], json!([]));
    }
}
