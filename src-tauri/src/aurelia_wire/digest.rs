use serde_json::Value;
use sha2::{Digest, Sha256};

pub(super) fn matches_delivery(delivery: &Value) -> bool {
    let Some(payload) = delivery.get("payload") else {
        return false;
    };
    let Some(expected) = payload.get("context_sha256").and_then(Value::as_str) else {
        return false;
    };
    let Some(content) = payload.get("content") else {
        return false;
    };

    let mut canonical = String::new();
    if append_appointment_json(content, &mut canonical).is_none() {
        return false;
    }
    let digest = Sha256::digest(canonical.as_bytes());
    let actual: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    expected == actual.as_str()
}

/// Writes canonical JSON for the value types in the appointment content schema.
fn append_appointment_json(value: &Value, output: &mut String) -> Option<()> {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
            output.push('{');
            for (index, (key, value)) in fields.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key).ok()?);
                output.push(':');
                append_appointment_json(value, output)?;
            }
            output.push('}');
        }
        Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                append_appointment_json(value, output)?;
            }
            output.push(']');
        }
        Value::String(_) | Value::Bool(_) => {
            output.push_str(&serde_json::to_string(value).ok()?);
        }
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
#[test]
fn shared_unicode_vector() {
    let vector: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/aurelia_wire/appointment-unicode.json"
    ))
    .expect("shared Unicode vector");
    let mut canonical = String::new();
    append_appointment_json(&vector["content"], &mut canonical).expect("canonical content");
    let canonical_hex: String = canonical
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        Some(canonical_hex.as_str()),
        vector["canonical_utf8_hex"].as_str()
    );

    let delivery = serde_json::json!({
        "payload": {
            "content": &vector["content"],
            "context_sha256": &vector["context_sha256"]
        }
    });
    assert!(matches_delivery(&delivery));
}
