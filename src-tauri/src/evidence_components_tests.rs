use super::*;
use crate::test_support::temp;

#[test]
fn each_kind_of_lock_file_gives_its_packages_and_nothing_made_up() {
    let project = temp("components");
    let write = |name: &str, text: &str| std::fs::write(project.0.join(name), text).unwrap();
    let sum = "ab".repeat(32);
    // As Git on Windows may check them out.
    write("Cargo.lock", &format!("version = 4\r\n\r\n[[package]]\r\nname = \"mine\"\r\nversion = \"0.1.0\"\r\n\r\n[[package]]\r\nname = \"serde\"\r\nversion = \"1.0.1\"\r\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\r\nchecksum = \"{sum}\"\r\n"));
    use base64::Engine as _;
    let integrity = base64::engine::general_purpose::STANDARD.encode([7u8; 64]);
    write("package-lock.json", &format!(r#"{{"lockfileVersion":3,"packages":{{"":{{"name":"mine"}},"node_modules/@a/b":{{"version":"2.0.0","integrity":"sha512-{integrity}"}},"node_modules/c/node_modules/d":{{"version":"3.0.0"}},"node_modules/w":{{"link":true}}}}}}"#));
    write("poetry.lock", "[[package]]\nname = \"requests\"\nversion = \"2.0\"\n\n[package.dependencies]\nversion = \"9\"\n");
    write("go.sum", "example.org/x v1.2.3 h1:abc\nexample.org/x v1.2.3/go.mod h1:def\n");
    write("requirements.txt", "# list\nFlask[async]==3.0.0 ; python_version > '3'\nloose>=1\n");
    write("yarn.lock", "x");
    let found = read(&project.0, ["src/a.rs", "Cargo.lock", "package-lock.json", "poetry.lock", "go.sum", "requirements.txt", "yarn.lock", "gone/Cargo.lock"].into_iter());
    let named: Vec<String> = found.components.iter().map(address).collect();
    assert_eq!(named, ["pkg:cargo/serde@1.0.1", "pkg:golang/example.org/x@v1.2.3", "pkg:npm/%40a/b@2.0.0", "pkg:npm/d@3.0.0", "pkg:pypi/flask@3.0.0", "pkg:pypi/requests@2.0"]);
    assert_eq!(found.components[0].hash, Some(("SHA-256", sum)));
    assert_eq!(found.components[2].hash, Some(("SHA-512", "07".repeat(64))));
    assert_eq!(found.read.len(), 5);
    assert_eq!(found.problems, ["requirements.txt: 1 without an exact version, so not listed.", "yarn.lock is of a kind that is not read here, so its packages are missing."]);

    let bom = cyclone(&found, "mine", "abc", "3e671687-395b-41f5-a30f-a58921a69b79", "2026-01-01T00:00:00Z");
    assert_eq!((bom["bomFormat"].as_str(), bom["specVersion"].as_str(), bom["components"].as_array().unwrap().len()), (Some("CycloneDX"), Some("1.5"), 6));
}

#[test]
fn a_damaged_lock_file_is_named() {
    let project = temp("components");
    std::fs::write(project.0.join("package-lock.json"), "{").unwrap();
    let found = read(&project.0, ["package-lock.json"].into_iter());
    assert!(found.components.is_empty() && found.read.is_empty());
    assert_eq!(found.problems, ["package-lock.json was not read: it is not JSON."]);
}
