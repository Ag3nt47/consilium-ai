//! A display catalogue, never a source of council members or automatic power requests.
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Card {
    id: String,
    name: String,
}

pub(crate) fn catalog_id(model: &str) -> Option<&'static str> {
    static CARDS: OnceLock<Vec<Card>> = OnceLock::new();
    let cards =
        CARDS.get_or_init(|| serde_json::from_str(include_str!("red_team.json")).expect("bundled model catalogue"));
    let name = model.trim().rsplit('/').next()?.to_ascii_lowercase();
    let name = name.split(':').next()?;
    cards
        .iter()
        .find(|c| name == c.id || name.eq_ignore_ascii_case(&c.name))
        .map(|c| c.id.as_str())
}

pub(crate) fn member_id(entry: &crate::customai::CustomAi) -> Option<&'static str> {
    if !entry.local {
        return None;
    }
    catalog_id(&entry.model).or_else(|| catalog_id(&entry.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_named_models_match_even_when_one_name_is_a_prefix() {
        let cards: Vec<Card> = serde_json::from_str(include_str!("red_team.json")).unwrap();
        assert_eq!(cards.len(), 15);
        for card in cards {
            assert_eq!(catalog_id(&card.name), Some(card.id.as_str()));
            assert_eq!(catalog_id(&format!("org/{}:latest", card.id)), Some(card.id.as_str()));
            assert_eq!(catalog_id(&format!("org/{}:q4", card.id)), Some(card.id.as_str()));
            assert_eq!(catalog_id(&format!("{}-other", card.id)), None);
        }
        assert_eq!(catalog_id("qwen3:4b"), None);
        assert_eq!(catalog_id(""), None);
    }
}
