//! Keep private, user-supplied reviewers out of automatic work and model downloads.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

// Exact legacy identifiers and display names, normalized as before. These are
// deny-only checks. They provide no model names, locations or installation data.
const RESTRICTED: &[&str] = &[
    "09c9336a90671876967da4578b37e1be424a4cd461cceb397f59d832acbfec5a",
    "128e21bec55f345b3990ea5616189d70874db70018a3a6f01cd01b85cefcbce3",
    "1b467e1f39732aac676ad1612db59f29ea98bf401800eb11cb7cd23f15d59266",
    "1e40710d88fb12135cb0030aed5ec10143b72d2d1da3dabfbafcb7ee190e3aff",
    "311c7c6def5c7175cf67e3daa1df9cec9fd48774eba13b318250a5d8c0e19b71",
    "3980a170c2289e253b5b2fd362dcf6ef0036c76d3e9addd5a5b7f1d6cc5e8d31",
    "3bbb4655a02e7a594a651ebee89905172f2c5a1df5de7a7f18f2f4aaeda874c2",
    "3dd546488f0a45c15c207a8f71d75d064ddc558b0a8b79c39628eb55c7a80e12",
    "6360c03c33c492d7d7c364ac08fd16d2ce88c52c9df45f1d7c4d30a86640e55c",
    "915eb80b0c9f44b4753dee58cda9198e235ebceb82eb273ba20ae121197e6648",
    "9787165b4c891b1fbbbbe6003343869f8747f19cde8c14a7fb8f7f05c3380b4e",
    "a6ad0d4d65c8cb24a3e6af67e8db005e20b55fb998bfd7874361c9de2125e1cb",
    "bf32f021c00475eb39cec0d9574fb25b49572a484a820e21c9102fde2c48dee7",
    "c7612533845181c8c0d3947788220e0a51a2c5ce0848bffbc8a287edbe48d366",
    "e462fcfe8f6918a47a9f717ec4db4d209230ab0815b8b871d3dcd2f326e7ae62",
    "ed807763cf032f74beee274a2777487d1a080c080651cc585ff959a9cc77d46f",
    "fee10425e8f5a7c13784181e41ba790d616d85752bd2fa468fae50fb50f3abb6",
    #[cfg(test)]
    "3539ecdd5c31afb0555e4adb5958af47c5d0fadfa619e38b211594801c0d4f0d",
];

pub(crate) fn private_marker(model: &str) -> Option<&'static str> {
    let name = model.trim().rsplit('/').next()?.split(':').next()?.to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    let fingerprint = crate::watchdog::hex_encode(&Sha256::digest(name.as_bytes()));
    RESTRICTED.contains(&fingerprint.as_str()).then_some("private")
}

/// A restricted name in any part of an archived tag makes the entire tag restore-only.
pub(crate) fn private_tag(model: &str) -> Option<&'static str> {
    model.split(['/', ':']).find_map(private_marker)
}

pub(crate) fn private_local_tag(model: &str, local: &[crate::customai::LocalModel]) -> Option<&'static str> {
    private_tag(model).or_else(|| {
        let wanted = crate::model_archive::identity(model);
        local.iter()
            .filter(|a| a.runner == "ollama" && a.host.as_deref().is_none_or(|host| host.is_empty() || host == "local"))
            .find(|a| crate::model_archive::identity(&a.model) == wanted && private_marker(&a.name).is_some())
            .map(|_| "private")
    })
}

pub(crate) fn member_id(entry: &crate::customai::CustomAi) -> Option<&'static str> {
    if !entry.local {
        return None;
    }
    private_marker(&entry.model).or_else(|| private_marker(&entry.name))
}

#[derive(Deserialize)]
struct BlueCard {
    id: String,
    source: String,
}

/// Match the complete local model tag. A similarly named repository, an arbitrary
/// registry, or the display name of a custom provider does not identify a Blue reviewer.
pub(crate) fn blue_catalog_id(model: &str) -> Option<&'static str> {
    static CARDS: OnceLock<Vec<BlueCard>> = OnceLock::new();
    static QUANT: OnceLock<regex::Regex> = OnceLock::new();
    let cards = CARDS.get_or_init(|| serde_json::from_str(include_str!("blue_team.json")).expect("bundled Blue Team catalogue"));
    let tag = model.trim().to_ascii_lowercase();
    let repo = match tag.split_once(':') {
        Some((repo, variant)) => {
            let quant = QUANT.get_or_init(|| regex::Regex::new(r"^(latest|i?q[1-8](?:_[a-z0-9]+)*|bf16|f16|f32)$").unwrap());
            if !quant.is_match(variant) || variant.split('_').any(|part| part == "cloud") {
                return None;
            }
            repo
        }
        None => tag.as_str(),
    };
    let short = repo.strip_prefix("registry.ollama.ai/library/").or_else(|| repo.strip_prefix("library/")).unwrap_or(repo);
    let source = repo.strip_prefix("hf.co/").or_else(|| repo.strip_prefix("huggingface.co/")).unwrap_or(repo);
    cards.iter().find(|card| short == card.id || source.eq_ignore_ascii_case(&card.source)).map(|card| card.id.as_str())
}

pub(crate) fn specialist_model(model: &str) -> bool {
    private_marker(model).is_some() || blue_catalog_id(model).is_some()
}

pub(crate) fn specialist_entry(entry: &crate::customai::CustomAi) -> bool {
    member_id(entry).is_some() || (entry.local && blue_catalog_id(&entry.model).is_some())
}

/// Custom agents keep the configured model as the provider's first preference.
/// Use the running catalogue, including explicitly enrolled remote-hosted local models.
pub(crate) fn specialist(id: &str) -> bool {
    crate::customai::by_id(id).is_some_and(|agent| agent.provider.is_some_and(|provider| {
        provider.local && (private_marker(agent.name).is_some() || provider.prefer.first().is_some_and(|tag| specialist_model(tag)))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blue_tags_require_the_catalogue_repository_and_a_local_variant() {
        let cards: Vec<BlueCard> = serde_json::from_str(include_str!("blue_team.json")).unwrap();
        for expected in ["blueteam-gguf", "damiapoquet_nanbeige4.3-3b-secops-gguf", "qwen4-35b-a3b-cyberdefence-gguf"] {
            assert!(cards.iter().any(|card| card.id == expected), "missing Blue Team reviewer {expected}");
        }
        for card in cards {
            for repo in [card.id.clone(), format!("library/{}", card.id), format!("registry.ollama.ai/library/{}", card.id),
                         card.source.clone(), format!("hf.co/{}", card.source), format!("huggingface.co/{}", card.source)] {
                for suffix in ["", ":latest", ":Q4_K_M", ":q8_0", ":IQ3_XXS", ":f16"] {
                    assert_eq!(blue_catalog_id(&format!(" {}{suffix} ", repo.to_uppercase())), Some(card.id.as_str()));
                }
            }
            for invalid in [format!("someone/{}", card.id), format!("hf.co/{}", card.id), format!("library/{}", card.source),
                            format!("{}-other", card.id), format!("{}:q4_k_m:latest", card.id), format!("{}:cloud", card.id),
                            format!("{}:q8_0-cloud", card.id), format!("{}:q4_cloud", card.id), format!("{}:", card.id)] {
                assert_eq!(blue_catalog_id(&invalid), None, "{invalid}");
            }
        }
        assert_eq!(blue_catalog_id("BlueTeam 1.5B"), None);
    }

    #[test]
    fn blue_reviewers_are_identified_by_local_model_and_red_names_stay_restricted() {
        let mut entry = crate::customai::CustomAi {
            id: "test-blue-identity".into(), name: "BlueTeam 1.5B".into(), model: "general:latest".into(),
            base_url: "http://localhost:11434/v1".into(), local: true, host: None, launcher: None,
        };
        assert!(!specialist_entry(&entry));
        entry.model = "blueteam-gguf:q4_k_m".into();
        assert!(specialist_entry(&entry));
        entry.local = false;
        assert!(!specialist_entry(&entry));
        entry.local = true;
        entry.model = "general:latest".into();
        entry.name = "fixture-private-reviewer".into();
        assert!(specialist_entry(&entry));
    }

    #[test]
    fn private_reviewers_are_matched_exactly_and_never_identified_in_the_marker() {
        for tag in ["fixture-private-reviewer", "org/FIXTURE-PRIVATE-REVIEWER:latest", " fixture-private-reviewer:q4 "] {
            assert_eq!(private_marker(tag), Some("private"));
        }
        for tag in ["fixture-private-reviewer-other", "other-fixture-private-reviewer", "qwen3:4b", ""] {
            assert_eq!(private_marker(tag), None);
        }
        for digest in RESTRICTED {
            assert_eq!(digest.len(), 64);
            assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
