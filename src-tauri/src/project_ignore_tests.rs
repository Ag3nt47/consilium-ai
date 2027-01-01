use super::*;
use crate::file_check_tests::project;

fn write(project: &Path, path: &str, text: &str) {
    let file = project.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn told_to_the_ais(project: &Path) -> String {
    crate::prompt::workspace_snapshot(project, true).unwrap().prompt.unwrap()
}

#[test]
fn what_a_tool_wrote_and_what_the_project_names_is_not_read_out() {
    let files = [("Cargo.lock", "a\n"), ("web/package-lock.json", "a\n"), ("app.js", "a\n"), ("data/big.csv", "a\n"), ("old/data/kept.csv", "a\n"), ("art/x.svg", "a\n")];
    let place = project(&files);
    for (path, _) in files { write(&place.0, path, &format!("changed in {path}\n")); }
    let plain = told_to_the_ais(&place.0);
    assert!(plain.contains("changed in app.js") && plain.contains("changed in data/big.csv"));
    assert!(!plain.contains("changed in Cargo.lock") && !plain.contains("changed in web/package-lock.json"));
    assert!(plain.contains("Cargo.lock") && plain.contains("web/package-lock.json"), "the change itself is never hidden: {plain}");
    assert!(!plain.contains(FILE));

    write(&place.0, FILE, "# exports\n/data/\n*.svg\n!Cargo.lock\n");
    let own = told_to_the_ais(&place.0);
    assert!(own.contains("changed in app.js") && own.contains("changed in Cargo.lock") && own.contains("changed in old/data/kept.csv"), "{own}");
    assert!(!own.contains("changed in data/big.csv") && !own.contains("changed in art/x.svg"));
    assert!(own.contains("leave these out") && own.contains("/data/, *.svg"));
}

#[test]
fn a_line_git_could_not_read_costs_nothing_but_itself() {
    let place = project(&[("app.js", "a\n")]);
    write(&place.0, "app.js", "changed here\n");
    write(&place.0, FILE, ":(top,bad)x\n../outside\n[z-a]\n**\n/\nnotes\n");
    assert!(told_to_the_ais(&place.0).contains("changed here"));
    assert_eq!(listed(&place.0).0, ["notes"]);
}

#[test]
fn generated_attributes_keep_names_in_status_and_contents_out_of_patches_and_search() {
    let place = project(&[
        (".gitattributes", "*.js linguist-generated=true\nsource.js linguist-generated=false\nlegacy.js linguist-generated\n"),
        ("source.js", "before\n"), ("bundle.js", "before\n"), ("legacy.js", "before\n"),
    ]);
    write(&place.0, "source.js", "source change\n");
    for name in ["bundle.js", "legacy.js", "new.js"] {
        write(&place.0, name, "generated change \n");
    }
    let snapshot = told_to_the_ais(&place.0);
    assert!(snapshot.contains("source change"), "{snapshot}");
    assert!(!snapshot.contains("generated change") && !snapshot.contains("trailing whitespace"), "{snapshot}");
    let paths = String::from_utf8(crate::restore::index_paths(&place.0).unwrap()).unwrap();
    assert!(paths.split('\0').any(|p| p == "source.js"));
    for name in ["bundle.js", "legacy.js", "new.js"] {
        assert!(snapshot.contains(name), "{snapshot}");
        assert!(!paths.split('\0').any(|p| p == name), "{paths:?}");
    }
}
