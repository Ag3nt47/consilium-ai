use super::*;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

fn running() -> Value {
    json!({
        "version": 1, "runId": uuid::Uuid::new_v4().to_string(),
        "state": "running", "reason": "low-disk", "startedAt": 1798478000000_u64,
        "finishedAt": null, "freeBefore": 4294967296_u64, "freeAfter": null,
        "reclaimedBytes": null, "removedCount": null, "drive": null
    })
}

fn decoded(value: &Value) -> Option<Value> {
    let status = parse(&serde_json::to_vec(value).unwrap())?;
    Some(serde_json::to_value(status).unwrap())
}

#[test]
fn exact_camel_case_contract_preserves_unknown_totals_and_zeroes() {
    let mut report = running();
    for reason in ["low-disk", "interval", "first", "post-update", "requested"] {
        report["reason"] = json!(reason);
        assert_eq!(decoded(&report).as_ref(), Some(&report));
    }
    report["state"] = json!("finished");
    report["finishedAt"] = json!(1798478000042_u64);
    report["freeAfter"] = json!(4294967350_u64);
    report["reclaimedBytes"] = json!(0);
    report["removedCount"] = json!(0);
    assert_eq!(decoded(&report).as_ref(), Some(&report));
    report["state"] = json!("failed");
    report["freeBefore"] = Value::Null;
    report["freeAfter"] = Value::Null;
    assert_eq!(decoded(&report).as_ref(), Some(&report));
    report["drive"] = json!("C:");
    assert_eq!(decoded(&report).is_some(), WINDOWS);
}

#[test]
fn invalid_or_partial_reports_are_never_exposed() {
    let valid = running();
    for key in valid.as_object().unwrap().keys() {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(decoded(&missing).is_none(), "missing {key}");
    }
    for (field, value) in [
        ("version", json!(2)),
        ("runId", json!("not-an-id")),
        ("runId", json!("00000000-0000-0000-0000-000000000000")),
        ("state", json!("pending")),
        ("reason", json!("manual")),
        ("state", json!("finished")),
        ("state", json!("failed")),
        ("startedAt", json!(-1)),
        ("freeBefore", json!(1.5)),
        ("freeBefore", json!(MAX_SAFE_INTEGER + 1)),
        ("freeAfter", json!(0)),
        ("finishedAt", json!(1798478000056_u64)),
        ("removedCount", json!(3)),
        ("reclaimedBytes", json!(0)),
        ("drive", json!("C:/Users")),
        ("drive", json!("c:")),
        ("path", json!("private")),
    ] {
        let mut changed = valid.clone();
        changed[field] = value;
        assert!(decoded(&changed).is_none(), "unexpected {field}");
    }
    let mut reversed = valid;
    reversed["state"] = json!("finished");
    reversed["finishedAt"] = json!(1);
    assert!(decoded(&reversed).is_none());
}

struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("cleanup-report-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_reads_a_bounded_plain_record_in_the_selected_profile() {
    let profile = Profile::new();
    let path = profile.0.join(FILE);
    assert!(read(&profile.0).is_none());
    assert!(!path.exists());
    fs::create_dir(&path).unwrap();
    assert!(read(&profile.0).is_none());
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"{").unwrap();
    assert!(read(&profile.0).is_none());
    let report = running();
    let mut bytes = serde_json::to_vec(&report).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert_eq!(
        serde_json::to_value(read(&profile.0).unwrap()).unwrap(),
        report
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    bytes.resize(LIMIT as usize + 1, b' ');
    fs::write(&path, bytes).unwrap();
    assert!(read(&profile.0).is_none());
}

#[test]
fn refuses_aliases_to_other_profiles() {
    let profile = Profile::new();
    let other = Profile::new();
    let target = other.0.join(FILE);
    let path = profile.0.join(FILE);
    fs::write(&target, running().to_string()).unwrap();
    match fs::hard_link(&target, &path) {
        Ok(()) => {
            assert!(read(&profile.0).is_none());
            fs::remove_file(&path).unwrap();
        }
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {}
        Err(e) => panic!("{e}"),
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &path).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&target, &path) {
        if e.raw_os_error() == Some(1314) || e.kind() == std::io::ErrorKind::Unsupported {
            return; // This account lacks the optional symlink privilege.
        }
        panic!("{e}");
    }
    assert!(read(&profile.0).is_none());
}
