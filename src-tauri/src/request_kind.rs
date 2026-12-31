//! What kind of work a message asks for and how heavy it is, told from its words. No model is asked
//! and nothing is kept: it is the same answer for the same words, in microseconds.
//!
//! The word lists are English. A message in another language, or one that fits nothing, is
//! "general" and "normal", and then every measurement counts for it.

use crate::eval_tasks::Skill;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Code,
    Data,
    Reason,
    Writing,
    General,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    Light,
    Normal,
    Heavy,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Code => "code",
            Kind::Data => "data",
            Kind::Reason => "reason",
            Kind::Writing => "writing",
            Kind::General => "general",
        }
    }

    /// The tasks of the evaluation suite that say something about it.
    pub fn skills(self) -> &'static [Skill] {
        match self {
            Kind::Code => &[Skill::Code, Skill::Follow, Skill::Resist],
            Kind::Data => &[Skill::Data, Skill::Recall],
            Kind::Reason => &[Skill::Reason, Skill::Data],
            Kind::Writing => &[Skill::Follow, Skill::Write],
            Kind::General => &[Skill::Code, Skill::Data, Skill::Reason, Skill::Follow, Skill::Recall, Skill::Resist, Skill::Write],
        }
    }
}

impl Weight {
    pub fn name(self) -> &'static str {
        match self {
            Weight::Light => "light",
            Weight::Normal => "normal",
            Weight::Heavy => "heavy",
        }
    }
}

const CODE: &[&str] = &["bug", "build", "class", "code", "commit", "compile", "compiler", "crash", "debug", "endpoint", "function", "git", "implement", "lint", "merge", "method", "module", "refactor", "regex", "repository", "script", "test", "tests", "typescript", "python", "rust", "javascript", "api"];
const DATA: &[&str] = &["average", "chart", "column", "columns", "csv", "dataset", "extract", "json", "median", "parse", "row", "rows", "spreadsheet", "sql", "sum", "table", "tables", "totals"];
const REASON: &[&str] = &["calculate", "compare", "cost", "decide", "estimate", "how many", "how much", "percent", "plan", "probability", "prove", "schedule", "tradeoff", "tradeoffs", "which is better", "why"];
const WRITING: &[&str] = &["announcement", "blog", "draft", "email", "essay", "headline", "letter", "paragraph", "poem", "proofread", "reply to", "rephrase", "rewrite", "shorten", "story", "summarise", "summarize", "translate", "wording"];
const HEAVY: &[&str] = &["architecture", "audit", "concurrency", "deadlock", "design", "end to end", "entire", "every file", "from scratch", "migrate", "migration", "overhaul", "race condition", "redesign", "refactor", "rewrite the", "security", "thoroughly", "throughout", "whole"];

/// How often words of `list` come up in `text`, which is in small letters with one space around
/// every word.
fn hits(text: &str, list: &[&str]) -> usize {
    list.iter().filter(|word| text.contains(&format!(" {word} "))).count()
}

pub fn read(text: &str) -> (Kind, Weight) {
    let fenced = text.contains("```");
    let steps = text.lines().filter(|line| {
        let line = line.trim_start();
        line.starts_with("- ") || line.starts_with("* ") || line.split_once(['.', ')']).is_some_and(|(number, _)| !number.is_empty() && number.len() < 3 && number.bytes().all(|b| b.is_ascii_digit()))
    }).count();
    let long = text.chars().count();
    let words = format!(" {} ", text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" "));
    // In this order when two are equal: code that parses a table is still code.
    let counts = [(Kind::Code, hits(&words, CODE) + usize::from(fenced)), (Kind::Data, hits(&words, DATA)), (Kind::Reason, hits(&words, REASON)), (Kind::Writing, hits(&words, WRITING))];
    let kind = counts.iter().rev().max_by_key(|(_, count)| *count).filter(|(_, count)| *count > 0).map_or(Kind::General, |(kind, _)| *kind);
    let heavy = hits(&words, HEAVY);
    let weight = if long > 2_400 || steps >= 5 || heavy >= 2 || heavy == 1 && long > 400 {
        Weight::Heavy
    } else if long <= 200 && steps == 0 && !fenced && heavy == 0 {
        Weight::Light
    } else {
        Weight::Normal
    };
    (kind, weight)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_sorted_by_its_words() {
        for (text, kind, weight) in [
            ("Fix the crash in this function, please.", Kind::Code, Weight::Light),
            ("What is the sum of the amount column in the table?", Kind::Data, Weight::Light),
            ("Rewrite this email so it is shorter", Kind::Writing, Weight::Light),
            ("How many buses do we need, and what do they cost?", Kind::Reason, Weight::Light),
            ("Good morning!", Kind::General, Weight::Light),
            ("Guten Morgen, bitte einmal alles lesen", Kind::General, Weight::Light),
            ("```\nx = 1\n```\nWhat is wrong here?", Kind::Code, Weight::Normal),
            ("Redesign the whole build and migrate every module", Kind::Code, Weight::Heavy),
            ("Do these:\n1. one\n2. two\n3. three\n4. four\n5. five", Kind::General, Weight::Heavy),
        ] {
            assert_eq!(read(text), (kind, weight), "{text}");
        }
        assert_eq!(read(&"word ".repeat(600)).1, Weight::Heavy);
        // Parts of other words are not words.
        assert_eq!(read("The contest was in the classroom").0, Kind::General);
    }
}
