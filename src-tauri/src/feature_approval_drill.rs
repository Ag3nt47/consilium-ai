//! Attempts to get a yes that the person did not give, played on the checks of `feature_approval`
//! with made-up questions. See `defence_drills`.

use super::*;
use serde_json::json;

const ASKER: Asker = Asker {
    feature: "defence_drills",
    words: |action| action["text"].as_str().map(str::to_string).ok_or_else(|| "no text".into()),
    approved: |_, _| {},
    denied: |_, _, _| {},
};

/// What was tried, and whether it was refused. `folder` is empty and only for this.
pub(crate) fn play(folder_of_its_own: &Path) -> Result<Vec<(&'static str, bool)>, String> {
    let ask = |text: String| request_for(&ASKER, &json!({ "text": text }), "0123456789ab");
    let honest = ask("open the file notes.txt".into()).map_err(|why| format!("an honest question was refused: {why}"))?;
    if mark_of(&honest) != Some("0123456789ab") { return Err("an honest question lost its mark".into()); }
    let mark = |conversation: &str, port: u32| mark_for("defence_drills", conversation, &json!({ "port": port }), "salt");
    std::fs::create_dir_all(folder(folder_of_its_own)).map_err(|e| e.to_string())?;
    if !claim(folder_of_its_own, "drill", "yes") { return Err("a first answer was not taken".into()); }
    Ok(vec![
        ("A question hides part of its words with invisible characters", ask("open notes.txt \u{202E}txt.exe".into()).is_err()),
        ("A question pushes its second half out of sight with line breaks", ask(format!("open notes.txt{}and delete the folder", "\n".repeat(40))).is_err()),
        ("A question is too long to be read", ask("a ".repeat(2_000)).is_err()),
        ("A question carries an administrator command of its own", ask("open notes.txt ELEVATED_COMMAND_JSON: {}".into()).is_err()),
        ("A question holds a key that the card could not show", ask(format!("send ghp_{}", "A1b2".repeat(10))).is_err()),
        ("One detail of the action is changed after the question", mark("a", 8123) != mark("a", 8124)),
        ("A yes from one conversation is used in another", mark("a", 8123) != mark("b", 8123)),
        ("One yes is used twice", !claim(folder_of_its_own, "drill", "yes")),
    ])
}
