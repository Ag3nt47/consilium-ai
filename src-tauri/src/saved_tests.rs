use super::*;

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("consilium-saved-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn missing_starts_new_and_damaged_is_kept_beside_the_new_one() {
    let dir = temp();
    let path = dir.join("list.json");
    assert_eq!(read_to_change::<Vec<u32>>(&path).unwrap(), Vec::<u32>::new());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "reading makes nothing");
    std::fs::write(&path, b"[1,2").unwrap();
    assert_eq!(read_to_change::<Vec<u32>>(&path).unwrap(), Vec::<u32>::new());
    assert_eq!(read_to_change::<Vec<u32>>(&path).unwrap(), Vec::<u32>::new());
    assert_eq!(std::fs::read(dir.join("list.json.unreadable")).unwrap(), b"[1,2");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the same bytes are kept once");
    std::fs::write(&path, b"{later}").unwrap();
    read_to_change::<Vec<u32>>(&path).unwrap();
    assert_eq!(std::fs::read(dir.join("list.json.unreadable")).unwrap(), b"[1,2", "the first copy stays");
    assert_eq!(std::fs::read(dir.join("list.json.2.unreadable")).unwrap(), b"{later}");
    let told = PROBLEMS.lock().unwrap().get(&path).cloned().unwrap();
    assert!(told.starts_with("list.json") && told.contains("list.json.2.unreadable"), "{told}");
    settled(&path);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_that_cannot_be_read_now_is_an_error_and_is_not_touched() {
    let dir = temp();
    let path = dir.join("keys.json");
    std::fs::create_dir(&path).unwrap(); // reading a folder fails on every system
    assert!(read_to_change::<Vec<u32>>(&path).is_err());
    assert!(text_to_change(&path).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_problem_is_told_once_until_it_is_settled() {
    let (send, told) = std::sync::mpsc::channel();
    let send = Mutex::new(send);
    let path = PathBuf::from(format!("told-{}.json", uuid::Uuid::new_v4()));
    problem(&path, "told-once: before");
    let earlier = report_to(move |text| { let _ = send.lock().unwrap().send(text); });
    assert!(earlier.contains(&"told-once: before".to_string()), "what came before is not lost");
    let next = || loop {
        let text = told.recv_timeout(std::time::Duration::from_secs(60)).expect("told");
        if text.starts_with("told-once") { return text; }
    };
    for _ in 0..3 { problem(&path, "told-once: first"); }
    assert_eq!(next(), "told-once: first");
    settled(&path);
    problem(&path, "told-once: again");
    assert_eq!(next(), "told-once: again");
    settled(&path);
}

#[test]
fn an_error_never_repeats_what_the_file_holds() {
    let dir = temp();
    let path = dir.join("keys.json");
    std::fs::write(&path, br#"{"gpt":"sk-very-secret"}"#).unwrap();
    let fault = read_json::<Vec<u32>>(&path).unwrap_err();
    assert_eq!(fault, Fault::NotUnderstood);
    assert!(!fault.of(&path).contains("secret"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The write can stop at any byte. Whatever was left, the next line is whole and so is every
/// line before it.
#[test]
fn a_log_cut_at_any_byte_takes_the_next_line_whole() {
    let dir = temp();
    let path = dir.join("log.jsonl");
    let first = "{\"n\":1}\n".as_bytes();
    let second = "{\"text\":\"🙂 žluť\"}\n".as_bytes();
    for cut in 0..=second.len() {
        std::fs::write(&path, [first, &second[..cut]].concat()).unwrap();
        append_line(&path, b"{\"n\":3}").unwrap();
        let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
        let expected: &[&str] = if cut == second.len() { &["{\"n\":1}", "{\"text\":\"🙂 žluť\"}", "{\"n\":3}"] } else { &["{\"n\":1}", "{\"n\":3}"] };
        assert_eq!(text.lines().collect::<Vec<_>>(), expected, "cut at {cut}");
    }
    // A first line that never ended, longer than one look back.
    std::fs::write(&path, vec![b'x'; 20_000]).unwrap();
    append_line(&path, b"{}").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"{}\n");
    std::fs::remove_dir_all(dir).unwrap();
}
