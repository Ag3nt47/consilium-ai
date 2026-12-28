//! Bounded symbolic tools. Accept a whole question and a compatible output
//! format, solve the supplied instance, and abstain on ambiguity or overflow.
macro_rules! rule {
    ($($pattern:literal),+ $(,)?) => {{
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(||
            regex::Regex::new(concat!(r"(?i)\A", $($pattern,)+ r"\z")).unwrap()
        );
        &*RE
    }};
}

#[path = "symbolic/arrange.rs"]
mod arrange;
#[path = "symbolic/graph.rs"]
mod graph;
#[path = "symbolic/logic.rs"]
mod logic;
#[path = "symbolic/program.rs"]
mod program;

fn count(s: &str) -> Option<usize> {
    let n = match s.to_ascii_lowercase().as_str() {
        "a" | "an" | "one" | "first" => 1,
        "zero" => 0,
        "two" | "second" => 2,
        "three" | "third" => 3,
        "four" | "fourth" => 4,
        "five" | "fifth" => 5,
        "six" | "sixth" => 6,
        "seven" | "seventh" => 7,
        "eight" | "eighth" => 8,
        "nine" | "ninth" => 9,
        "ten" | "tenth" => 10,
        "eleven" => 11,
        "twelve" => 12,
        _ => s.parse().ok()?,
    };
    (n <= 1_000_000).then_some(n)
}

fn number_format(spec: &str) -> bool {
    spec.is_empty() || rule!(
        r"(?:(?:give|answer|return|write|output|reply|provide)(?: only)?(?: with)? )?(?:just |only )?(?:the |an? )?(?:final |total )?",
        r"(?:number|count|integer|value|digits|answer)(?: only| alone)?"
    ).is_match(spec)
}

fn names(s: &str) -> Option<Vec<&str>> {
    let names = s
        .split([',', ' '])
        .filter(|word| !word.is_empty() && !word.eq_ignore_ascii_case("and"))
        .collect::<Vec<_>>();
    (names.len() >= 2
        && names.len() <= 12
        && names.iter().enumerate().all(|(i, s)| {
            s.len() <= 24
                && s.bytes().all(|b| b.is_ascii_alphabetic())
                && !names[..i].iter().any(|t| t.eq_ignore_ascii_case(s))
        }))
    .then_some(names)
}

fn position(names: &[&str], who: &str) -> Option<usize> {
    names.iter().position(|s| s.eq_ignore_ascii_case(who))
}

fn unique<T>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 4096
        || !task.is_ascii()
        || task
            .bytes()
            .any(|b| b.is_ascii_control() && !b"\r\n\t".contains(&b))
    {
        return None;
    }
    if let Some((intro, body)) = task.split_once('\n') {
        if body.contains('=') || body.contains("insert(") {
            let intro = intro.trim().trim_end_matches('.');
            return if body.contains('{') && body.contains('[') && intro.contains("edge")
                || intro.to_ascii_lowercase().contains("prerequisite")
            {
                graph::mapping(intro, body.trim())
            } else {
                program::solve(intro, body)
            };
        }
    }
    if task.len() > 2048 || !task.contains('?') {
        return None;
    }
    let plain = task.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let (question, spec) = plain.trim_end_matches('.').split_once('?')?;
    let spec = spec.trim();
    let lower = question.to_ascii_lowercase();
    if lower.contains(':')
        && (lower.contains("two-way")
            || lower.contains("undirected")
            || lower.contains("bidirectional"))
    {
        return graph::undirected(question, spec);
    }
    if lower.contains("routes from ") || lower.contains("paths from ") {
        return graph::routes(question, spec);
    }
    let (premises, query) = question.rsplit_once(". ")?;
    let facts: Vec<_> = premises.split(". ").collect();
    if facts.len() > 28 {
        return None;
    }
    let header = facts.first()?.to_ascii_lowercase();
    if header.contains("circular")
        || header.contains("around a")
        || header.contains("once each")
        || header.contains("exactly once")
        || header.contains("times at")
        || header.contains("starts at")
        || header.contains("different ")
        || header.contains("each perform")
        || header.contains("each run")
    {
        return arrange::solve(&facts, query, spec);
    }
    if header.starts_with("exactly ")
        || lower.contains("must ")
        || lower.contains("only if ")
        || lower.contains("unless ")
        || lower.contains("possibly both")
        || lower.contains("required,")
    {
        return logic::solve(&facts, query, spec);
    }
    None
}
