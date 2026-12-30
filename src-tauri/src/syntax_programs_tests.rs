use super::*;
use crate::test_support::temp;

/// Bash on Windows may be the one of WSL, which does not see this folder.
fn here(name: &str) -> bool {
    !(cfg!(windows) && name == "bash") && crate::searchpath::dirs().into_iter().any(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)).is_file())
}

#[test]
fn a_file_is_read_by_its_own_program_and_never_run() {
    let folder = temp("syntax-programs");
    let cases = [
        ("bash", "sh", "touch ran\nshopt -s extglob\ncase x in !(a|b)) ;; esac\n", "echo 1\nif true; then\n  echo 1\n"),
        ("gofmt", "go", "package a\n\nfunc a() {}\n", "package a\nfunc a() {\n  b(\n}\n"),
        ("php", "php", "<?php touch('ran');\n", "<?php\nfunction a( {\n"),
        ("ruby", "rb", "BEGIN { File.write('ran', '') }\nputs 1\n", "def a\n  if\nend\n"),
    ];
    for (program, kind, right, wrong) in cases {
        if !here(program) { eprintln!("not checked, {program} is not installed"); continue; }
        let file = format!("read.{kind}");
        std::fs::write(folder.0.join(&file), right).unwrap();
        assert_eq!(fault(kind, right, &folder.0, &file), None, "{program}");
        std::fs::write(folder.0.join(&file), wrong).unwrap();
        let (line, why) = fault(kind, wrong, &folder.0, &file).unwrap_or_else(|| panic!("{program} missed it"));
        assert!(line >= 2 && why.starts_with(program), "{program}: {line} {why}");
    }
    assert!(!folder.0.join("ran").exists(), "a file that is read must not run");
}

#[test]
fn another_shells_script_and_another_language_are_left_alone() {
    let folder = temp("syntax-programs-other");
    let zsh = "#!/bin/zsh\nif true; then\n";
    std::fs::write(folder.0.join("read.sh"), zsh).unwrap();
    assert_eq!(fault("sh", zsh, &folder.0, "read.sh"), None);
    assert!(reads("go") && !reads("rs") && !reads("txt"));
}
