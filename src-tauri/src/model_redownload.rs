//! Re-fetch a previously archived local tag through this computer's Ollama service.
//! A fresh download can differ from the archived version. Never change the archive.

use crate::model_archive::{self, installed, Receipt};
use crate::ollama::DEFAULT_OLLAMA_URL;
use std::time::Duration;

fn eligible(model: &str, receipts: &[Receipt]) -> Result<(), String> {
    model_archive::manifest_path(model)?;
    if !receipts.iter().any(|receipt| receipt.model == model) {
        return Err("Choose a model from the list of archived models.".into());
    }
    // A component that looks like a host must never select a different registry.
    let (namespace, name) = model.split_once('/').unwrap_or(("library", model));
    let lower = name.to_ascii_lowercase();
    let (base, tag) = lower.split_once(':').unwrap_or((&lower, "latest"));
    if namespace.contains('.')
        || namespace.eq_ignore_ascii_case("localhost")
        || base.ends_with("-cloud")
        || tag == "cloud"
        || tag.ends_with("-cloud")
    {
        return Err("This tag can only be restored from its archive.".into());
    }
    Ok(())
}

pub(crate) async fn redownload(model: String) -> Result<String, String> {
    let receipts = tokio::task::spawn_blocking(model_archive::archived)
        .await
        .map_err(|e| e.to_string())??;
    eligible(&model, &receipts)?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    if installed(&model, &model_archive::inventory(&client, "tags").await?)?.is_some() {
        return Err("This model is already installed. No download started.".into());
    }

    let response = client
        .post(format!("{DEFAULT_OLLAMA_URL}/api/pull"))
        .timeout(Duration::from_secs(4 * 60 * 60))
        .json(&serde_json::json!({ "model": model, "stream": false }))
        .send()
        .await
        .map_err(|e| format!("Ollama could not confirm the download. Check the installed models: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Ollama could not download this tag (HTTP {}). The archive is unchanged.",
            response.status()
        ));
    }
    #[derive(serde::Deserialize)]
    struct Pull {
        status: String,
        error: Option<String>,
    }
    let reply = crate::web_answer::json::<Pull>(response)
        .await
        .map_err(|e| format!("Invalid download response from Ollama: {e}"))?;
    if reply.status != "success" || reply.error.is_some() {
        return Err("Ollama did not confirm a successful download. Check the installed models.".into());
    }
    let tags = model_archive::inventory(&client, "tags").await?;
    let tag = installed(&model, &tags)?
        .filter(|tag| tag.size > 0 && !tag.digest.is_empty())
        .ok_or("Ollama did not list the downloaded model with a size and digest.")?;
    let digest = tag.digest.clone();
    let downloaded = model.clone();
    tokio::task::spawn_blocking(move || model_archive::verify_installed(&downloaded, &digest))
        .await
        .map_err(|e| e.to_string())??;
    Ok(format!("Downloaded {model} to Ollama. The archive is unchanged."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ollama::OllamaTagModel;

    #[test]
    fn requires_the_archived_tag_and_rejects_registry_and_cloud_names() {
        let receipt = |model: &str| Receipt {
            model: model.into(),
            bytes: 123,
            folder: String::new(),
        };
        assert!(eligible("demo:7b", &[]).is_err());
        assert!(eligible("demo:7b", &[receipt("demo:3b")]).is_err());
        for good in ["demo", "org/demo:7b", "demo2.5:7b-q4_K_M"] {
            assert!(eligible(good, &[receipt(good)]).is_ok(), "{good}");
        }
        for bad in [
            "../demo",
            "localhost/demo",
            "other.org/demo",
            "host:123/demo",
            "a/b/c",
            "demo:cloud",
            "demo:7b-cloud",
            "demo-cloud:latest",
        ] {
            assert!(eligible(bad, &[receipt(bad)]).is_err(), "{bad}");
        }
    }

    #[test]
    fn archived_catalog_entries_can_redownload_when_not_remote_or_cloud() {
        let cards: Vec<serde_json::Value> = serde_json::from_str(include_str!("red_team.json")).unwrap();
        for card in cards {
            let id = card["id"].as_str().unwrap();
            for model in [id.to_owned(), format!("org/{id}:7b"), format!("demo:{id}")] {
                let receipt = Receipt {
                    model: model.clone(),
                    bytes: 123,
                    folder: String::new(),
                };
                assert!(eligible(&model, &[receipt]).is_ok(), "{model}");
            }
            // A dot in the namespace component still fails the host-like registry guard.
            let namespaced = format!("{id}/demo:latest");
            let receipt = Receipt {
                model: namespaced.clone(),
                bytes: 123,
                folder: String::new(),
            };
            assert_eq!(eligible(&namespaced, &[receipt]).is_ok(), !id.contains('.'), "{namespaced}");
        }
    }

    #[test]
    fn installed_tag_detection_covers_aliases_and_rejects_ambiguity() {
        let tag = |name: &str| serde_json::from_value::<OllamaTagModel>(serde_json::json!({"name": name})).unwrap();
        assert!(installed("demo", &[tag("registry.ollama.ai/library/Demo:latest")])
            .unwrap()
            .is_some());
        assert!(installed("demo", &[tag("org/demo"), tag("demo:7b")]).unwrap().is_none());
        assert!(installed("demo", &[tag("demo"), tag("demo:latest")]).is_err());
        assert!(installed(
            "demo",
            &[OllamaTagModel {
                model: "demo".into(),
                ..tag("other")
            }]
        )
        .is_err());
    }
}
