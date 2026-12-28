//! Per-computer opt-in. No project remote, linked peer or packaged value selects an update source.
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "update-source.json";
const CHOOSE: &str = "Choose a GitHub repository you own in Settings → Updates first.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    repository: String,
}

pub(crate) fn valid(repository: &str) -> bool {
    let Some((owner, name)) = repository.split_once('/') else { return false };
    (1..=39).contains(&owner.len()) && !owner.starts_with('-') && !owner.ends_with('-') && !owner.contains("--")
        && owner.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && (1..=100).contains(&name.len()) && !matches!(name, "." | "..") && !name.to_ascii_lowercase().ends_with(".git")
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub(crate) fn get(data: &Path) -> Result<Option<String>, String> {
    let path = data.join(FILE);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot read the local update source. Check Settings → Updates.".into()),
    };
    if !metadata.is_file() || metadata.len() > 1024 {
        return Err(CHOOSE.into());
    }
    let source: Source = serde_json::from_slice(&std::fs::read(path).map_err(|_| CHOOSE)?).map_err(|_| CHOOSE)?;
    if !valid(&source.repository) {
        return Err(CHOOSE.into());
    }
    Ok(Some(source.repository))
}

pub(crate) fn require(data: &Path) -> Result<String, String> {
    get(data)?.ok_or_else(|| CHOOSE.to_owned())
}

/// The CLI account can change while the app is open. Never use the saved selection
/// alone as permission to contact its release or Actions endpoints.
pub(crate) async fn verified(data: &Path) -> Result<Option<String>, String> {
    let Some(repository) = get(data)? else { return Ok(None) };
    verify(data, &repository).await?;
    ensure_current(data, &repository)?;
    Ok(Some(repository))
}

pub(crate) fn ensure_current(data: &Path, repository: &str) -> Result<(), String> {
    if require(data)? != repository {
        return Err("The update repository changed. Check for updates again.".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Viewer {
    login: String,
    repository: Option<OwnedRepository>,
}

#[derive(Deserialize)]
struct OwnedRepository {
    #[serde(rename = "nameWithOwner")]
    name: String,
    visibility: String,
}

fn owned(repository: &str, result: &str) -> Result<String, String> {
    let viewer: Viewer = serde_json::from_str(result)
        .map_err(|_| "Could not verify your GitHub account. Sign in with gh auth login and try again.")?;
    if !repository.split_once('/').is_some_and(|(owner, _)| owner.eq_ignore_ascii_case(&viewer.login)) {
        return Err("Choose a repository owned by the signed-in GitHub user, or switch accounts with gh auth switch.".into());
    }
    let found = viewer.repository.ok_or("GitHub could not find that repository in your account. Check its name and access.")?;
    if !valid(&found.name) || !found.name.eq_ignore_ascii_case(repository) {
        return Err("That repository is no longer at the selected address. Choose it again in Settings → Updates.".into());
    }
    if found.visibility != "PUBLIC" {
        return Err("Choose a public repository. Consilium downloads release files without sending your GitHub credentials.".into());
    }
    Ok(found.name)
}

/// Ask for a repository on the authenticated viewer, never a URL supplied by a caller.
/// This verifies the owner and canonical repository name together, including after a transfer.
pub(crate) async fn verify(data: &Path, repository: &str) -> Result<String, String> {
    if !valid(repository) {
        return Err("Enter a GitHub repository as owner/name.".into());
    }
    let (_, name) = repository.split_once('/').ok_or(CHOOSE)?;
    let result = crate::ci::github_output(data, &[
        "api", "--hostname", "github.com", "graphql", "-f",
        "query=query($name:String!){viewer{login repository(name:$name){nameWithOwner visibility}}}",
        "-f", &format!("name={name}"), "--jq", ".data.viewer",
    ]).await.map_err(|_| "Cannot verify your GitHub repository. Install GitHub CLI, run gh auth login for github.com and check your connection.")?;
    owned(repository, &result)
}

fn save(data: &Path, repository: Option<String>) -> Result<Option<String>, String> {
    let path = data.join(FILE);
    if let Some(repository) = repository {
        let source = Source { repository };
        let bytes = serde_json::to_vec(&source).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&path, &bytes).map_err(|e| format!("Cannot save the update source: {e}"))?;
        Ok(Some(source.repository))
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("Cannot disconnect the update source: {error}")),
        }
    }
}

pub(crate) async fn set(data: &Path, repository: Option<String>) -> Result<Option<String>, String> {
    let verified = match repository {
        Some(name) => Some(verify(data, &name).await?),
        None => None,
    };
    save(data, verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_owner_and_repository_components_are_accepted() {
        for name in ["abc/desktop", "My-Account/repo.name_1", "a/.github"] {
            assert!(valid(name), "{name}");
        }
        for name in ["", "x", "/x", "x/", "a/b/c", "a/b.git", "a/b.GIT", "a/.", "a/..",
                     "a/b?tag", "github.com/a", "a/b%2Fc", "-a/b", "a-/b", "a--b/c", "a_b/c",
                     "a/b ", " a/b", "a/b\n", "a\\b/c", "a/ø", "https://github.com/a/b"] {
            assert!(!valid(name), "{name}");
        }
        assert!(!valid(&format!("{}/repo", "a".repeat(40))));
        assert!(!valid(&format!("a/{}", "b".repeat(101))));
    }

    #[test]
    fn ownership_requires_the_authenticated_viewer_and_exact_repository() {
        let response = r#"{"login":"Alice","repository":{"nameWithOwner":"Alice/App","visibility":"PUBLIC"}}"#;
        assert_eq!(owned("alice/app", response).unwrap(), "Alice/App");
        assert!(owned("other/App", response).is_err());
        assert!(owned("alice/old-name", response).is_err());
        assert!(owned("alice/app", r#"{"login":"Alice","repository":null}"#).is_err());
        assert!(owned("alice/app", r#"{"login":"Alice","repository":{"nameWithOwner":"other/App","visibility":"PUBLIC"}}"#).is_err());
        for visibility in ["PRIVATE", "INTERNAL"] {
            assert!(owned("alice/app", &response.replace("PUBLIC", visibility)).unwrap_err().contains("public repository"));
        }
        assert!(owned("alice/app", "{}").is_err());
    }

    #[tokio::test]
    async fn local_selection_is_offline_reusable_and_disconnect_does_not_guess_a_source() {
        let root = std::env::temp_dir().join(format!("consilium-source-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(get(&root).unwrap(), None);
        assert_eq!(verified(&root).await.unwrap(), None);
        assert!(require(&root).is_err());
        save(&root, Some("Alice/App".into())).unwrap();
        assert!(set(&root, Some("../bad".into())).await.is_err());
        assert_eq!(require(&root).unwrap(), "Alice/App");
        assert!(ensure_current(&root, "other/App").is_err());
        std::fs::write(root.join(FILE), r#"{"repository":"../bad"}"#).unwrap();
        assert!(get(&root).is_err());
        assert_eq!(set(&root, None).await.unwrap(), None);
        assert_eq!(get(&root).unwrap(), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
