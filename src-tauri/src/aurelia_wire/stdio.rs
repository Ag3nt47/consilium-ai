use super::replay::ReplyCache;
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use time::OffsetDateTime;
use uuid::Uuid;

const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Serves an already-established local channel. The channel owner verifies peer identity.
pub(super) fn serve(
    reader: impl BufRead,
    writer: impl Write,
    now: impl FnMut() -> OffsetDateTime,
) -> io::Result<()> {
    serve_instance(reader, writer, now, Uuid::new_v4())
}

fn serve_instance(
    mut reader: impl BufRead,
    mut writer: impl Write,
    mut now: impl FnMut() -> OffsetDateTime,
    instance: Uuid,
) -> io::Result<()> {
    let instance = instance.to_string();
    write_frame(
        &mut writer,
        &json!({
            "wire_version": "1.0",
            "provider_instance_id": instance,
        }),
    )?;

    let mut cache = ReplyCache::default();
    let mut frame = Vec::new();
    loop {
        frame.clear();
        let length = (&mut reader)
            .take((MAX_FRAME_BYTES + 1) as u64)
            .read_until(b'\n', &mut frame)?;
        if length == 0 {
            return Ok(());
        }
        if length > MAX_FRAME_BYTES || frame.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid Aurelia provider frame length",
            ));
        }

        let reply = serde_json::from_slice::<Value>(&frame)
            .ok()
            .and_then(|exchange| {
                let fields = exchange.as_object()?;
                if fields.len() != 3 {
                    return None;
                }
                let decision = fields.get("decision")?;
                let delivery = fields.get("delivery")?;
                // Bind the approval and delivery to this child process. An old
                // approval stays invalid even if only its delivery is rerouted.
                let has_instance = |value: &Value| {
                    value
                        .pointer("/destination/instance_id")
                        .and_then(Value::as_str)
                        == Some(instance.as_str())
                };
                if !has_instance(decision) || !has_instance(delivery) {
                    return None;
                }
                cache.receive(fields.get("request")?, decision, delivery, now())
            });
        write_frame(&mut writer, reply.as_ref().unwrap_or(&Value::Null))?;
    }
}

fn write_frame(writer: &mut impl Write, frame: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, frame).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::format_description::well_known::Rfc3339;

    fn fixture(source: &str) -> Value {
        serde_json::from_str(source).expect("Wire Bus fixture")
    }

    fn clock() -> OffsetDateTime {
        OffsetDateTime::parse("2026-12-16T15:00:13Z", &Rfc3339).expect("fixture time")
    }

    fn exchange_for(instance: Uuid) -> Value {
        let mut exchange = json!({
            "request": fixture(include_str!("../../tests/fixtures/aurelia_wire/context-share-request.json")),
            "decision": fixture(include_str!("../../tests/fixtures/aurelia_wire/context-share-approved.json")),
            "delivery": fixture(include_str!("../../tests/fixtures/aurelia_wire/context-share-delivery.json"))
        });
        let id = json!(instance.to_string());
        exchange["decision"]["destination"]["instance_id"] = id.clone();
        exchange["delivery"]["source"]["instance_id"] = id.clone();
        exchange["delivery"]["destination"]["instance_id"] = id;
        exchange
    }

    fn exchange_frames(input: &str, instance: Uuid) -> Vec<Value> {
        let mut output = Vec::new();
        serve_instance(input.as_bytes(), &mut output, clock, instance).expect("provider session");
        String::from_utf8(output)
            .expect("UTF-8 replies")
            .lines()
            .map(fixture)
            .collect()
    }

    #[test]
    fn validates_and_replays_on_one_stream() {
        let instance = Uuid::new_v4();
        let exchange = exchange_for(instance);

        let mut edited = exchange.clone();
        edited["delivery"]["payload"]["content"]["data"]["entities"][0]["place"] =
            json!("Another Place");

        let mut reuse = exchange.clone();
        reuse["delivery"]["message_id"] = json!("d373eece-5aad-4466-9f2b-63c7f97dd89c");
        reuse["delivery"]["idempotency_key"] = json!("aurelia-stdio-second-delivery");

        let input = format!("{{\n{edited}\n{exchange}\n{exchange}\n{reuse}\n");
        let replies = exchange_frames(&input, instance);

        assert_eq!(replies.len(), 6);
        assert_eq!(
            replies[0],
            json!({"wire_version": "1.0", "provider_instance_id": instance.to_string()})
        );
        assert!(replies[1].is_null(), "malformed JSON was accepted");
        assert!(replies[2].is_null(), "edited content was accepted");
        assert!(replies[3].is_object(), "approved delivery was rejected");
        assert_eq!(
            replies[4], replies[3],
            "retry did not return the original reply"
        );
        assert!(replies[5].is_null(), "another delivery reused the grant");
    }

    #[test]
    fn a_new_provider_requires_a_new_approval() {
        let original = Uuid::new_v4();
        let replacement = Uuid::new_v4();
        let old_exchange = exchange_for(original);
        let mut redirected = old_exchange.clone();
        redirected["delivery"]["destination"]["instance_id"] = json!(replacement.to_string());
        let fresh_exchange = exchange_for(replacement);

        let input = format!("{old_exchange}\n{redirected}\n{fresh_exchange}\n");
        let replies = exchange_frames(&input, replacement);
        assert_eq!(replies[1], Value::Null, "old session reused its approval");
        assert_eq!(
            replies[2],
            Value::Null,
            "retargeted delivery reused its approval"
        );
        assert_eq!(replies[3]["source"]["instance_id"], replacement.to_string());
    }

    #[test]
    fn closes_on_oversized_or_truncated_frames() {
        let mut oversized = vec![b' '; MAX_FRAME_BYTES];
        oversized.push(b'\n');

        for frame in [oversized.as_slice(), b"{}"] {
            let mut output = Vec::new();
            let error = serve(frame, &mut output, clock).expect_err("invalid frame");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(String::from_utf8(output).unwrap().lines().count(), 1);
        }
    }
}
