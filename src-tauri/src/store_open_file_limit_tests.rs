//! Bulk deletion must fit a small per-process open-file limit (256 for a macOS app).
#![cfg(unix)]

use super::*;

/// Run by the next test in a child process, so only that process has a small file limit.
#[test]
#[ignore = "needs the lowered open-file limit that bulk_delete_fits_a_small_open_file_limit sets"]
fn bulk_delete_under_the_inherited_open_file_limit() {
    let dir = std::env::temp_dir().join(format!("consilium-test-{}", uuid::Uuid::new_v4()));
    let store = Store::new(dir.clone()).unwrap();
    let ids: Vec<String> = (0..200).map(|index| store.create(&format!("chat {index}")).unwrap().id).collect();
    assert_eq!(store.delete_many(&ids).unwrap(), 200);
    assert!(store.list().is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bulk_delete_fits_a_small_open_file_limit() {
    // Deleting more conversations than the limit must not need one open lock file for each.
    let output = std::process::Command::new("sh")
        .args(["-c", "ulimit -n 96 && exec \"$0\" \"$@\""])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::open_file_limit_tests::bulk_delete_under_the_inherited_open_file_limit",
            "--ignored",
            "--test-threads=1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)
    );
}
