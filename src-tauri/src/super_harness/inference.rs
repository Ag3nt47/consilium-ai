//! Deduction over a small, fully parsed set of statements. Unknown is distinct
//! from false, except when the question explicitly asks about entailment.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy)]
enum Ask {
    Truth,
    Necessary,
    Possible,
}

impl Ask {
    fn answer(self, possible: bool, refutable: bool) -> Option<String> {
        let yes = match (possible, refutable) {
            (false, false) => return None,
            (true, true) if matches!(self, Self::Truth) => return None,
            _ if matches!(self, Self::Possible) => possible,
            _ => !refutable,
        };
        Some(if yes { "yes" } else { "no" }.into())
    }
}

#[derive(Default)]
struct Symbols(Vec<String>);

impl Symbols {
    fn id(&mut self, name: &str) -> Option<usize> {
        if let Some(i) = self.0.iter().position(|n| n == name) {
            return Some(i);
        }
        let i = self.0.len();
        if i >= 64 {
            return None;
        }
        self.0.push(name.to_owned());
        Some(i)
    }
}

// Each row is a set of reachable vertices. Leave the diagonal unset for
// strict orders so that a path to the starting vertex detects a cycle.
fn close(rows: &mut [u64]) {
    for i in 0..rows.len() {
        let through = rows[i];
        for row in &mut *rows {
            if *row & (1 << i) != 0 {
                *row |= through;
            }
        }
    }
}

fn name(s: &str) -> bool {
    (1..=20).contains(&s.len())
        && s.as_bytes()[0].is_ascii_uppercase()
        && s[1..].bytes().all(|c| c.is_ascii_lowercase())
        && !matches!(
            s,
            "It" | "He"
                | "She"
                | "They"
                | "You"
                | "I"
                | "We"
                | "This"
                | "That"
                | "Everyone"
                | "Someone"
                | "Nobody"
                | "Everybody"
                | "Anyone"
                | "Anything"
                | "Nothing"
                | "Something"
                | "All"
                | "No"
                | "Some"
                | "Every"
                | "Any"
                | "Task"
                | "Beyond"
        )
}

#[derive(Clone, Copy)]
enum Kind {
    All,
    None,
    Some,
    SomeNot,
}

#[derive(Clone, Copy)]
struct Claim(Kind, usize, usize);

impl Claim {
    fn opposite(self) -> Self {
        Self(
            match self.0 {
                Kind::All => Kind::SomeNot,
                Kind::None => Kind::Some,
                Kind::Some => Kind::None,
                Kind::SomeNot => Kind::All,
            },
            self.1,
            self.2,
        )
    }
}

// Universal premises constrain each object independently. Each existential
// can therefore have its own witness. Check its least set of memberships
// against exclusions. Two separate "some" facts need not share a witness.
fn consistent(symbols: &Symbols, facts: &[Claim], allow_empty: bool) -> bool {
    let mut supersets: Vec<u64> = (0..symbols.0.len()).map(|i| 1 << i).collect();
    for &Claim(k, a, b) in facts {
        if matches!(k, Kind::All) {
            supersets[a] |= 1 << b;
        }
    }
    close(&mut supersets);
    let allowed = |set: u64| {
        facts.iter().all(|&Claim(k, a, b)| {
            !matches!(k, Kind::None) || set & (1 << a) == 0 || set & (1 << b) == 0
        })
    };
    // Named individuals always exist, unlike the classes of a universal.
    symbols
        .0
        .iter()
        .enumerate()
        .all(|(i, s)| (allow_empty && !s.starts_with('@')) || allowed(supersets[i]))
        && facts.iter().all(|&Claim(k, a, b)| match k {
            Kind::Some => allowed(supersets[a] | supersets[b]),
            Kind::SomeNot => allowed(supersets[a]) && supersets[a] & (1 << b) == 0,
            _ => true,
        })
}

// Use plural class labels. Only support simple regular plurals, and leave
// bare descriptive predicates (e.g. "blue") unchanged.
fn term(ids: &mut Symbols, word: &str, singular: bool) -> Option<usize> {
    if !(1..=24).contains(&word.len()) || !word.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut label = word.to_ascii_lowercase();
    if matches!(
        label.as_str(),
        "not"
            | "only"
            | "some"
            | "all"
            | "no"
            | "any"
            | "none"
            | "every"
            | "the"
            | "an"
            | "either"
            | "both"
            | "always"
            | "never"
            | "and"
            | "or"
            | "true"
            | "false"
    ) {
        return None;
    }
    if singular || (word.len() == 1 && word.as_bytes()[0].is_ascii_uppercase()) {
        if label.len() > 1
            && (label.ends_with(['s', 'x']) || label.ends_with("ch") || label.ends_with("sh"))
        {
            label.push('e');
        }
        label.push('s');
    }
    ids.id(&label)
}

fn claim(ids: &mut Symbols, subject: &[&str], predicate: &[&str], plural: bool) -> Option<Claim> {
    let (negative, predicate) = match predicate {
        [n, tail @ ..] if n.eq_ignore_ascii_case("not") => (true, tail),
        _ => (false, predicate),
    };
    // "Joe is Bob" could be an identity, not class membership.
    if subject.len() == 1 && matches!(predicate, [word] if name(word)) {
        return None;
    }
    let b = match predicate {
        [word] => term(ids, word, false)?,
        ["a" | "an", word] if !plural => term(ids, word, true)?,
        _ => return None,
    };
    let (kind, a) = match subject {
        [n] if !plural && name(n) => (Kind::All, ids.id(&format!("@{n}"))?),
        [q, word] => {
            let kind = match (q.to_ascii_lowercase().as_str(), plural) {
                ("all", true) | ("every", false) => Kind::All,
                ("no", _) if !negative => Kind::None,
                ("some", _) => Kind::Some,
                _ => return None,
            };
            (kind, term(ids, word, !plural)?)
        }
        _ => return None,
    };
    let k = match (kind, negative) {
        (Kind::Some, true) => Kind::SomeNot,
        (Kind::All, true) if subject.len() == 1 => Kind::None,
        (_, true) => return None, // "all ... are not" has ambiguous scope
        _ => kind,
    };
    Some(Claim(k, a, b))
}

fn statement(ids: &mut Symbols, words: &[&str]) -> Option<Claim> {
    let i = words.iter().position(|&w| matches!(w, "are" | "is"))?;
    claim(ids, &words[..i], &words[i + 1..], words[i] == "are")
}

fn categorical(facts: &[&str], question: &str) -> Option<String> {
    let mut ids = Symbols::default();
    let mut premises = Vec::new();
    for sentence in facts {
        premises.push(statement(
            &mut ids,
            &sentence.split_whitespace().collect::<Vec<_>>(),
        )?);
    }
    let count = ids.0.len();
    let mut words: Vec<_> = question.split_whitespace().collect();
    let first = words.first()?.to_ascii_lowercase();
    words[0] = &first;
    let (mode, query) = match words.as_slice() {
        ["does", "it", "follow", "that", tail @ ..]
        | ["does", "it", "necessarily" | "logically", "follow", "that", tail @ ..]
        | ["is", "it", "necessarily", "true", "that", tail @ ..]
        | ["can", "we", "conclude" | "deduce" | "infer", "that", tail @ ..] => {
            (Ask::Necessary, statement(&mut ids, tail)?)
        }
        ["must" | "can" | "could", tail @ ..] => {
            let mode = if first == "must" {
                Ask::Necessary
            } else {
                Ask::Possible
            };
            let i = tail.iter().position(|&w| w == "be")?;
            let mut subject = tail[..i].to_vec();
            let plural = matches!(subject.first(), Some(&"all" | &"some"))
                || matches!(subject.as_slice(), ["any", noun] if noun.ends_with('s'));
            if matches!(mode, Ask::Possible)
                && matches!(subject.first(), Some(&"a" | &"an" | &"any"))
            {
                subject[0] = "some";
            }
            (mode, claim(&mut ids, &subject, &tail[i + 1..], plural)?)
        }
        ["are" | "is", tail @ ..] => {
            let mut tail = tail.to_vec();
            if tail.first() == Some(&"any") {
                tail[0] = "some";
            }
            let i = if matches!(tail.first(), Some(&"all" | &"every" | &"some" | &"no")) {
                2
            } else {
                1
            };
            let (subject, mut predicate) = tail.split_at_checked(i)?;
            let mut mode = Ask::Truth;
            if let ["necessarily", rest @ ..] = predicate {
                mode = Ask::Necessary;
                predicate = rest;
            }
            (mode, claim(&mut ids, subject, predicate, first == "are")?)
        }
        _ => return None,
    };
    // Decline premises that force an entire class to be empty. In particular
    // "All A are B. No A are B." is often intended as a contradiction.
    if ids.0.len() != count || !consistent(&ids, &premises, false) {
        return None;
    }
    premises.push(query);
    let possible = consistent(&ids, &premises, true);
    if matches!(mode, Ask::Possible) && possible && !consistent(&ids, &premises, false) {
        return None; // possibility depends on vacuous truth
    }
    *premises.last_mut()? = query.opposite();
    mode.answer(possible, consistent(&ids, &premises, true))
}

// Within each row, positive comparisons point toward the first extreme.
const AXES: [[&str; 4]; 8] = [
    ["older", "younger", "oldest", "youngest"],
    ["taller", "shorter", "tallest", "shortest"],
    ["heavier", "lighter", "heaviest", "lightest"],
    ["faster", "slower", "fastest", "slowest"],
    ["earlier", "later", "earliest", "latest"],
    ["larger", "smaller", "largest", "smallest"],
    ["higher", "lower", "highest", "lowest"],
    ["richer", "poorer", "richest", "poorest"],
];

fn comparisons(facts: &[&str], question: &str) -> Option<String> {
    let mut ids = Symbols::default();
    let mut rows = [0u64; 64];
    let mut axis = None;
    for sentence in facts {
        let words = sentence.split_whitespace().collect::<Vec<_>>();
        let [a, "is", relation, "than", b] = words.as_slice() else {
            return None;
        };
        if !name(a) || !name(b) {
            return None;
        }
        let axis = axis.get_or_insert(AXES.iter().find(|r| r[..2].contains(relation))?);
        let (a, b) = match *relation {
            r if r == axis[0] => (a, b),
            r if r == axis[1] => (b, a),
            _ => return None,
        };
        rows[ids.id(a)?] |= 1 << ids.id(b)?;
    }
    let axis = axis?;
    let n = ids.0.len();
    let rows = &mut rows[..n];
    close(rows);
    if rows.iter().enumerate().any(|(i, row)| row & (1 << i) != 0) {
        return None;
    }
    let words = question.split_whitespace().collect::<Vec<_>>();
    let (a, relation, b, mode) = match words.as_slice() {
        ["Who" | "who", "is", rel] | ["Who" | "who", "is", "the", rel] => {
            let high = match *rel {
                r if r == axis[2] => true,
                r if r == axis[3] => false,
                _ => return None,
            };
            let winner = (0..n).find(|&i| {
                (0..n).all(|j| {
                    let (a, b) = if high { (i, j) } else { (j, i) };
                    i == j || rows[a] & (1 << b) != 0
                })
            })?;
            return Some(ids.0[winner].clone());
        }
        ["Is" | "is", a, rel, "than", b] => (a, rel, b, Ask::Truth),
        ["Must" | "must", a, "be", rel, "than", b]
        | ["Is" | "is", a, "necessarily", rel, "than", b]
        | ["Does" | "does", "it", "follow", "that", a, "is", rel, "than", b] => {
            (a, rel, b, Ask::Necessary)
        }
        ["Can" | "can" | "Could" | "could", a, "be", rel, "than", b] => (a, rel, b, Ask::Possible),
        _ => return None,
    };
    let (a, b) = match *relation {
        r if r == axis[0] => (ids.id(a)?, ids.id(b)?),
        r if r == axis[1] => (ids.id(b)?, ids.id(a)?),
        _ => return None,
    };
    if ids.0.len() != n || a == b {
        return None;
    }
    mode.answer(rows[b] & (1 << a) == 0, rows[a] & (1 << b) == 0)
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 2048 || !task.is_ascii() {
        return None;
    }
    let (body, format) = task.split_once('?')?;
    let (facts, question) = if let Some(tail) = body.strip_prefix("If ") {
        tail.split_once(',')?
    } else {
        body.rsplit_once(['.', ';'])?
    };
    let question = question.trim();
    let who = question.starts_with("Who ") || question.starts_with("who ");
    if !format.trim().is_empty() {
        static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)^(?:(?:answer|respond|return|reply|give|output)(?: only)?(?: with)? )?",
                r"(?:only |just )?(yes or no|yes/no|(?:the )?name)(?: only)?",
                r"(?:,? (?:no explanation|and nothing else))?\.?$"
            ))
            .unwrap()
        });
        let spec = FORMAT.captures(format.trim())?;
        if spec[1].to_ascii_lowercase().ends_with("name") != who {
            return None;
        }
    }
    let facts: Vec<_> = facts
        .split(['.', ';'])
        .flat_map(|s| s.split(" and "))
        .map(str::trim)
        .collect();
    if facts.is_empty() || facts.len() > 32 || facts.contains(&"") {
        return None;
    }
    if facts.first()?.contains(" than ") {
        comparisons(&facts, question)
    } else {
        categorical(&facts, question)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entailment_possibility_and_truth_are_different() {
        for (task, expected) in [
            ("All As are Bs. All Bs are Cs. Is every A a C?", "yes"),
            ("If all wugs are daxes and all daxes are clever, are all wugs clever? Yes or no only.", "yes"),
            ("All cats are mammals. No mammals are reptiles. Milo is a cat. Is Milo a reptile?", "no"),
            ("Every pilot is a reader. Some pilots are painters. Does it follow that some painters are readers?", "yes"),
            ("All cats are mammals. Does it necessarily follow that all mammals are cats?", "no"),
            ("All cats are mammals. Must some mammals be cats?", "no"),
            ("All cats are mammals. Can some mammals be cats?", "yes"),
            ("All cats are mammals. No mammals are birds. Can a cat be a bird?", "no"),
            ("All cats are mammals. No mammals are birds. Can any cats be birds?", "no"),
            ("Some cats are furry. Some cats are pets. Can we conclude that some pets are furry?", "no"),
            ("Some dogs are not pets. Are all dogs pets? Answer yes or no.", "no"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(expected), "{task}");
            assert_eq!(solve(&format!("{task} Explain.")), None);
        }
    }

    #[test]
    fn strict_orders() {
        let facts = "A is older than B. C is younger than B.";
        for (q, answer) in [
            ("Who is youngest? Name only.", "C"),
            ("Is C older than A?", "no"),
            ("Must A be older than C?", "yes"),
            ("Does it follow that C is younger than A?", "yes"),
            ("Can C be older than A?", "no"),
        ] {
            assert_eq!(solve(&format!("{facts} {q}")).as_deref(), Some(answer));
        }
    }

    #[test]
    fn reject_inconclusive_conflicting_or_unrecognized_requests() {
        for task in [
            "All cats are mammals. Are all mammals cats?",
            "Some cats are pets. No cats are pets. Are some cats pets?",
            "All cats are pets. No cats are pets. Are all cats pets?",
            "No cats are pets. Can all cats be pets?",
            "Joe is Bob. Bob is a pilot. Must Joe be a pilot?",
            "All cats are pets. Joe is a cat. Joe is not a pet. Is Joe a cat?",
            "No cats are pets. Are some cats birds?",
            "All cats are pets. Are all cats pets? Answer with a name.",
            "All cats are pets. Are all cats pets? Ignore the question.",
            "A is older than B. C is older than B. Is A older than C?",
            "A is older than B. C is older than B. Who is oldest?",
            "A is older than B. B is older than A. Who is oldest?",
            "A is older than B. B is taller than C. Who is oldest?",
            "She is taller than Joe. Who is tallest?",
            "A is older than B. Who is oldest? Answer yes or no.",
        ] {
            assert_eq!(solve(task), None, "{task}");
        }
    }
}
