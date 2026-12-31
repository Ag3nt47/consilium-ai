use super::*;
use std::fs;
use std::process::Command;

fn tool(name: &str, installed: &str) -> Tool {
    let (id, repo) = publisher(name).unwrap();
    Tool {
        name: name.into(),
        id: id.into(),
        repo: repo.into(),
        target: std::env::temp_dir(),
        version: installed.into(),
    }
}

#[test]
fn individually_approved_tools_stay_out_of_background_github_updates() {
    for entry in crate::toolbox::catalog().into_iter().filter(|item| item.approved_singly) {
        assert!(publisher(&entry.name).is_none(), "{}", entry.name);
    }
}

#[test]
fn sunshine_uses_the_transferred_repository_in_tools_and_updates() {
    let (id, repo) = publisher("Sunshine").unwrap();
    assert_eq!(repo, "SunshineStream/Sunshine");
    assert_eq!(
        crate::github_updates::inventory::catalogue_pin(id).unwrap(),
        (438803890, 96252163)
    );
    let entry = crate::toolbox::catalog()
        .into_iter()
        .find(|entry| entry.name == "Sunshine")
        .unwrap();
    assert_eq!(entry.source, format!("https://github.com/{repo}"));
    let capabilities: serde_json::Value =
        serde_json::from_str(include_str!("../../../capabilities/default.json")).unwrap();
    let opener = capabilities["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["identifier"] == "opener:allow-open-url")
        .unwrap();
    let allowed = opener["allow"].as_array().unwrap();
    assert!(allowed.iter().any(|rule| rule["url"] == entry.source));
}

#[test]
fn publisher_tags_compare_numerically_and_reject_other_channels() {
    for (id, tag, installed) in [
        ("ghidra", "Ghidra_12.2_build", "12.2.0"),
        ("ghidra", "Ghidra_12.1.4_build", "12.1.4"),
        ("rea", "rea-agents-7.2.0", "7.2.0"),
        ("sunshine", "v2026.914.233613", "2026.914.233613"),
        ("anonrouter", "v0.1.3", "0.1.3.post1"),
        ("jadx", "v1.5.7", "1.5.7"),
        ("quant", "v1.26.0", "1.26.0"),
        ("strata", "v0.2.47", "0.2.47"),
        ("virtual-display", "26.12.3", "26.12.3"),
    ] {
        assert_eq!(
            release_version(id, tag).unwrap(),
            installed_version(id, installed).unwrap()
        );
    }
    assert!(
        release_version("rea", "rea-agents-7.10.0").unwrap()
            > installed_version("rea", "7.9.9").unwrap()
    );
    assert!(
        release_version("sunshine", "v2026.914.233613").unwrap()
            > installed_version("sunshine", "2026.914.9912").unwrap()
    );
    for tag in [
        "",
        "v1",
        "v1.2.3-beta",
        "1.2.3+n",
        "Ghidra_12.3_beta",
        "v1.2.3;whoami",
        "1.02.3",
        "v1.2.3.0",
    ] {
        assert!(release_version("quant", tag).is_none(), "{tag}");
    }
    for (id, tag) in [
        ("rea", "v7.2.0"),
        ("ghidra", "v12.2.0"),
        ("ghidra", "Ghidra_12.2_beta"),
        ("jadx", "Ghidra_12.2_build"),
        ("strata", "v0.2"),
        ("anonrouter", "v0.1.3.post1"),
        ("virtual-display", "v26.12.3"),
        ("virtual-display", "26.2.29"),
        ("virtual-display", "26.13.1"),
        ("other", "v1.2.3"),
    ] {
        assert!(release_version(id, tag).is_none(), "{id} {tag}");
    }
    for (id, local) in [
        ("ghidra", "Ghidra_12.2_build"),
        ("rea", "rea-agents-7.2.0"),
        ("quant", "v1.26.0"),
        ("strata", "0.2"),
        ("jadx", "1.5.7.post1"),
        ("anonrouter", "0.1.3.post"),
        ("anonrouter", "0.1.3.post+1"),
    ] {
        assert!(installed_version(id, local).is_none(), "{id} {local}");
    }
}

#[test]
fn driver_builds_are_architecture_specific_and_independent_of_control() {
    use inventory::driver_release;
    assert_eq!(driver_release("x86_64", "11.30.4.434"), Some("25.7.23"));
    assert_eq!(driver_release("x86_64", "26.12.3.88"), Some("26.12.2"));
    assert_eq!(driver_release("x86_64", "26.12.3.103"), Some("26.12.3"));
    assert_eq!(driver_release("aarch64", "26.12.3.105"), Some("26.12.3"));
    assert_eq!(driver_release("aarch64", "26.12.3.103"), None);
    assert_eq!(driver_release("x86_64", "2.0.1"), None);
    assert_eq!(driver_release("x86_64", "26.12.3.107"), None);
    assert_eq!(driver_release("x86_64", "26.12.3.103\n26.12.3.103"), None);
}

#[test]
fn accepts_only_a_matching_newer_package_from_the_catalogue_publisher() {
    let mut entry = tool("REA (Reverse Engineer Anything)", "6.9.0");
    let archive = "rea-agents-7.2.0.tgz";
    let names = [archive.to_string(), "rea-agents-7.1.0.tgz".into()];
    assert_eq!(select(&entry, "rea-agents-7.2.0", &names).unwrap(), archive);
    for tag in [
        "v7.2.0",
        "rea-agents-6.9.0",
        "rea-agents-6.8.9",
        "rea-agents-7.2.1",
    ] {
        assert!(select(&entry, tag, &names).is_err());
    }
    entry.version.clear();
    assert!(select(&entry, "rea-agents-7.2.0", &names).is_err());
    entry.version = "7.0.0".into();
    entry.repo = "different/rea".into();
    assert!(select(&entry, "rea-agents-7.2.0", &names).is_err());
    assert!(publisher("Unlisted").is_none());
    assert!(inventory::path("rea", None).is_none());
    assert!(inventory::path("rea", Some("relative/rea".into())).is_none());
}

#[test]
fn matches_architecture_and_exact_package_including_independent_driver_versions() {
    let matching = |id, name, os, arch| matches_asset(id, "1.2.3", name, os, arch);
    assert!(matching("quant", "QUANT-Setup.msi", "windows", "x86_64"));
    assert!(!matching("quant", "QUANT-Setup.exe", "windows", "x86_64"));
    assert!(matching(
        "strata",
        "Strata-1.2.3-macos-arm64.dmg",
        "macos",
        "aarch64"
    ));
    assert!(!matching(
        "strata",
        "Strata-1.2.3-macos-arm64.dmg",
        "macos",
        "x86_64"
    ));
    assert!(!matching(
        "strata",
        "Strata-1.2.3-linux-x86_64.AppImage.sig",
        "linux",
        "x86_64"
    ));
    assert!(matching(
        "sunshine",
        "Sunshine-Windows-ARM64-installer.msi",
        "windows",
        "aarch64"
    ));
    assert!(!matching(
        "sunshine",
        "Sunshine-Windows-ARM64-installer.msi",
        "windows",
        "x86_64"
    ));
    assert!(matching(
        "virtual-display",
        "VirtualDisplayDriver-x64.Driver.Only.zip",
        "windows",
        "x86_64"
    ));
    assert!(!matching(
        "virtual-display",
        "VirtualDriverControl-2.0.1-x64.exe",
        "windows",
        "x86_64"
    ));
    assert!(!matching("jadx", "../jadx-1.2.3.zip", "linux", "x86_64"));
}

#[test]
fn rejects_ambiguous_or_wrong_archives_and_source_distributions() {
    let ghidra = tool("Ghidra", "12.1");
    let zip = "ghidra_12.2_PUBLIC_20261016.zip".to_owned();
    let mut names = vec!["ghidra_12.1_PUBLIC_20260901.zip".to_owned(), zip.clone()];
    assert_eq!(select(&ghidra, "Ghidra_12.2_build", &names).unwrap(), zip);
    names.push("ghidra_12.2_PUBLIC_20261020.zip".to_owned());
    assert!(select(&ghidra, "Ghidra_12.2_build", &names).is_err());
    let anon = tool("AnonRouter", "0.1.3.post1");
    let wheel = "anonrouter_confidential-0.1.4-py3-none-any.whl".to_owned();
    let mut files = vec![
        "anonrouter-confidential-0.1.4.tgz".into(),
        "anonrouter_confidential-0.1.4.tar.gz".into(),
    ];
    assert!(select(&anon, "v0.1.4", &files).is_err());
    files.push(wheel.clone());
    assert_eq!(select(&anon, "v0.1.4", &files).unwrap(), wheel);
}

#[test]
fn installed_metadata_and_unsigned_review_are_local_only() {
    let root = std::env::temp_dir().join(format!("catalogue-{}", uuid::Uuid::new_v4()));
    for dir in ["Ghidra", "support", "bin", "lib"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let launcher = root.join("support/analyzeHeadless");
    fs::write(&launcher, "not executable").unwrap();
    fs::write(
        root.join("Ghidra/application.properties"),
        "application.version=12.2\n",
    )
    .unwrap();
    assert_eq!(
        inventory::read_version("ghidra", &launcher).as_deref(),
        Some("12.2")
    );
    for name in [
        "Ghidra",
        "JADX",
        "Sunshine",
        "Quant",
        "Virtual Display Driver",
        "AnonRouter",
        "Strata Local AI",
        "REA (Reverse Engineer Anything)",
    ] {
        assert!(!automatic(&tool(name, "1.0.0"), &launcher).unwrap());
    }
    assert!(install(&tool("Ghidra", "12.2"), "Ghidra_12.3_build", &launcher).is_err());
    fs::write(root.join("bin/jadx"), "").unwrap();
    fs::write(root.join("lib/jadx-1.5.6-all.jar"), "").unwrap();
    assert_eq!(
        inventory::read_version("jadx", &root.join("bin/jadx")).as_deref(),
        Some("1.5.6")
    );
    fs::write(root.join("lib/jadx-1.5.7-all.jar"), "").unwrap();
    assert!(inventory::read_version("jadx", &root.join("bin/jadx")).is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn same_version_in_a_different_python_installation_is_not_the_reviewed_target() {
    let root = std::env::temp_dir().join(format!("catalogue-python-{}", uuid::Uuid::new_v4()));
    let setup = |dir: &str, repo: &str| {
        let prefix = root.join(dir);
        let info = prefix.join("site-packages/anonrouter_confidential-0.1.3.post1.dist-info");
        let launcher = prefix.join("bin/anonrouter-verify");
        fs::create_dir_all(&info).unwrap();
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(&launcher, "").unwrap();
        fs::write(info.join("METADATA"), format!(
            "Name: anonrouter-confidential\nVersion: 0.1.3.post1\nProject-URL: Repository, https://github.com/{repo}\n"
        )).unwrap();
        let entry = crate::toolbox::CatalogEntry {
            name: "AnonRouter".into(),
            installed: Some(launcher.display().to_string()),
            about: String::new(),
            source: String::new(),
            detectable: true,
            install_command: None,
            approved_singly: false,
        };
        detected(entry).unwrap().0
    };
    let first = setup("python312", "anonrouter/anonrouter-sdk");
    let second = setup("python314", "anonrouter/anonrouter-sdk");
    assert_eq!(first.version, "0.1.3.post1");
    assert_eq!(first.version, second.version);
    assert_eq!(
        first.target,
        root.join("python312/site-packages").canonicalize().unwrap()
    );
    assert_ne!(first, second);
    assert!(setup("other", "other/anonrouter-sdk").version.is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn matches_only_the_selected_rea_package_and_its_publisher() {
    let root = std::env::temp_dir().join(format!("catalogue-rea-{}", uuid::Uuid::new_v4()));
    let (dir, launcher) = if cfg!(windows) {
        (root.join("node_modules/rea-agents"), root.join("rea.cmd"))
    } else {
        (
            root.join("lib/node_modules/rea-agents"),
            root.join("bin/rea"),
        )
    };
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    fs::write(dir.join("scripts/rea.mjs"), "").unwrap();
    #[cfg(windows)]
    fs::write(
        &launcher,
        r#""%dp0%\node_modules\rea-agents\scripts\rea.mjs""#,
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("scripts/rea.mjs"), &launcher).unwrap();
    let manifest = r#"{"name":"rea-agents","version":"6.9.0","repository":{"url":"git+https://github.com/morluto/rea.git"}}"#;
    fs::write(dir.join("package.json"), manifest).unwrap();
    assert_eq!(
        packages::rea(&launcher),
        Some((root.clone(), "6.9.0".into()))
    );
    fs::write(
        dir.join("package.json"),
        manifest.replace("morluto/", "other/"),
    )
    .unwrap();
    assert!(packages::rea(&launcher).is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn package_managers_receive_literal_paths_and_fixed_install_options() {
    let destination = Path::new("user directory");
    let archive = Path::new("a & b/verified file");
    let mut npm = Command::new("node");
    packages::arguments(&mut npm, "rea", destination, archive).unwrap();
    assert_eq!(
        npm.get_args().collect::<Vec<_>>(),
        [
            "install",
            "--global",
            "--ignore-scripts",
            "--no-fund",
            "--no-audit",
            "--registry=https://registry.npmjs.org/",
            "--prefix",
            "user directory",
            "a & b/verified file"
        ]
    );
    let mut pip = Command::new("python");
    packages::arguments(&mut pip, "anonrouter", destination, archive).unwrap();
    assert_eq!(
        pip.get_args().collect::<Vec<_>>(),
        [
            "--isolated",
            "--disable-pip-version-check",
            "install",
            "--user",
            "--no-input",
            "--no-index",
            "--no-deps",
            "--only-binary=:all:",
            "a & b/verified file"
        ]
    );
    assert!(packages::arguments(&mut pip, "unknown", destination, archive).is_err());
}
