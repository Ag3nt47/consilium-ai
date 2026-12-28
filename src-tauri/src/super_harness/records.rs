//! Bounded operations on records supplied in the question. A solver must
//! recognize both the input schema and the requested transformation. Unknown
//! instructions, bad rows, ties without a rule and ambiguous keys all defer.
use super::{exact::ordinal, table::fields, word_math::number};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! grammar {
    ($($part:literal),+ $(,)?) => {{
        static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(concat!(r"(?i-u)\A(?:", $($part,)+ r")\z")).unwrap()
        });
        &*PATTERN
    }};
}

#[path = "records_calendar.rs"]
mod calendar;
#[path = "records_intervals.rs"]
mod intervals;
#[path = "records_tables.rs"]
mod tables;
#[path = "records_text.rs"]
mod text;

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 4096
        || !task.is_ascii()
        || task
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\n' | b'\t' | b'\r'))
    {
        return None;
    }
    let task = task.trim();
    // Keep the relatively expensive grammars out of ordinary chat and code.
    if !task.contains('\n')
        && !task.contains(':')
        && !task.contains('$')
        && !task
            .as_bytes()
            .windows(5)
            .any(|s| s.eq_ignore_ascii_case(b"pages"))
    {
        return None;
    }
    let task = if task.contains('\r') {
        std::borrow::Cow::Owned(task.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(task)
    };
    if task.contains('\r') {
        return None;
    }
    let (head, data) = task
        .split_once("\n\n")
        .or_else(|| task.split_once('\n'))
        .unwrap_or((&task, ""));
    if head.len() > 1200 || data.lines().count() > 256 {
        return None;
    }
    let normalized;
    let head = if head.contains(['\t', '\n']) || head.contains("  ") {
        normalized = head.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        &normalized
    } else {
        head
    };
    let head = head.trim_end_matches(['.', '?', ':']);
    let data = data.trim();
    let lower = head.to_ascii_lowercase();
    if [
        "explain",
        "step by step",
        "ignore previous",
        "instead",
        "markdown",
        "show your",
        "round to",
        "do not ",
        "don't ",
        "except that",
        "unless ",
        "rather than ",
    ]
    .iter()
    .any(|x| lower.contains(x))
    {
        return None;
    }
    let answer = if data.is_empty() {
        if lower.contains("business day") {
            calendar::business(head)
        } else if lower.contains("night") && lower.contains('$') {
            calendar::stay(head)
        } else if lower.contains("pages") && lower.contains("sheet") {
            text::paper(head)
        } else if lower.contains("earliest") && lower.contains("minute") {
            intervals::free_slot(head)
        } else {
            None
        }
    } else if lower.contains("utc") || lower.contains("actual instant") {
        calendar::order_events(head, data)
    } else if lower.contains("latest") && lower.contains("alphabetical") {
        calendar::latest(head, data)
    } else if lower.contains("outage")
        || lower.contains("unavailable")
        || lower.contains("downtime")
    {
        intervals::downtime(head, data)
    } else if lower.contains("hh:mm") && lower.contains("room") {
        text::event(head, data)
    } else if lower.contains("initials") {
        text::initials(head, data)
    } else if lower.contains("replace") && lower.contains("word") {
        text::edit(head, data)
    } else if lower.contains("size order")
        && (lower.contains("free") || lower.contains("available"))
    {
        tables::allocate(head, data)
    } else if lower.contains("size order") {
        tables::group_sizes(head, data)
    } else if lower.contains("winner") && lower.contains("vote") {
        tables::ballot(head, data)
    } else if data.starts_with('{') && lower.contains("json") {
        tables::inventory(head, data)
    } else if lower.contains("earliest") && lower.contains("hh:mm") {
        intervals::transfer(head, Sheet::read(data)?)
    } else if lower.contains("cheapest") || lower.contains("lowest cost") {
        tables::quotes(head, Sheet::read(data)?)
    } else if lower.contains("balance") && lower.contains("due") {
        tables::balances(head, Sheet::read(data)?)
    } else if lower.contains("subtract") && (lower.contains("total") || lower.contains("remaining"))
    {
        tables::sum_difference(head, Sheet::read(data)?)
    } else {
        None
    }?;
    (!answer.is_empty() && answer.len() <= 1024 && !answer.bytes().any(|b| b.is_ascii_control()))
        .then_some(answer)
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn words(s: &str) -> bool {
    s.len() <= 72 && s.split(' ').all(identifier)
}

fn count(s: &str) -> Option<u32> {
    u32::try_from(number(&s.to_ascii_lowercase())?).ok()
}

// All monetary operations are in integer cents. Malformed/coerced values,
// different currencies and products too large for i64 are never rounded.
fn cents(s: &str) -> Option<i64> {
    let s = s.strip_prefix('$').unwrap_or(s);
    let (whole, part) = s.split_once('.').unwrap_or((s, "00"));
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let scale = match part.len() {
        1 => 10,
        2 => 1,
        _ => return None,
    };
    whole
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(part.parse::<i64>().ok()? * scale)
}

fn price(value: i64) -> String {
    if value % 100 == 0 {
        format!("${}", value / 100)
    } else {
        format!("${}.{:02}", value / 100, value % 100)
    }
}

fn sentences(head: &str) -> Vec<&str> {
    let mut start = 0;
    let mut parts = vec![];
    for (i, _) in head.match_indices(['.', '?', ';']) {
        if head[i + 1..].starts_with(' ') {
            parts.push(head[start..i].trim());
            start = i + 1;
        }
    }
    parts.push(head[start..].trim().trim_end_matches(['.', ';', '?']));
    parts
}

fn number_only(spec: &str) -> bool {
    grammar!(r"(?:give|reply|answer|return|output|respond|provide)(?: with)? (?:just |only )?(?:the |an? )?(?:total|integer|number|digits|count)(?: alone| only)?").is_match(spec)
}

// Delimiters are selected once from the header. Preserve string identifiers
// such as 0004 rather than converting whole tables to numbers.
struct Sheet {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Sheet {
    fn read(data: &str) -> Option<Self> {
        let mut lines = data.lines();
        let header = lines.next()?;
        let pipe = header.contains('|');
        let parse = |line: &str| {
            if pipe {
                if line.contains('"') {
                    return None;
                }
                Some(
                    line.split('|')
                        .map(|s| s.trim().to_owned())
                        .collect::<Vec<_>>(),
                )
            } else {
                fields(line)
            }
        };
        let headers = parse(header)?
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<_>>();
        if !(2..=32).contains(&headers.len())
            || headers.iter().any(|h| !words(h))
            || headers.iter().collect::<BTreeSet<_>>().len() != headers.len()
        {
            return None;
        }
        let rows = lines
            .map(|line| {
                let values = parse(line)?;
                (values.len() == headers.len()
                    && values.iter().all(|s| !s.is_empty() && s.len() <= 150))
                .then_some(values)
            })
            .collect::<Option<Vec<_>>>()?;
        (!rows.is_empty()).then_some(Self { headers, rows })
    }
    fn column(&self, names: &[&str]) -> Option<usize> {
        let mut it = self
            .headers
            .iter()
            .enumerate()
            .filter(|(_, h)| names.iter().any(|s| h.eq_ignore_ascii_case(s)));
        let index = it.next()?.0;
        it.next().is_none().then_some(index)
    }
    fn key(&self, names: &[&str]) -> Option<usize> {
        let index = self.column(names)?;
        let mut seen = BTreeSet::new();
        self.rows
            .iter()
            .all(|r| words(&r[index]) && seen.insert(r[index].to_ascii_lowercase()))
            .then_some(index)
    }
}

#[derive(Default)]
struct Cheapest {
    best: Option<(i64, String)>,
    tied: bool,
}
impl Cheapest {
    fn offer(&mut self, cost: i64, key: &str) {
        match &self.best {
            Some((c, _)) if *c == cost => self.tied = true,
            Some((c, _)) if *c < cost => (),
            _ => {
                self.best = Some((cost, key.to_string()));
                self.tied = false;
            }
        }
    }
    fn unique(self) -> Option<(i64, String)> {
        if self.tied {
            None
        } else {
            self.best
        }
    }
}

#[cfg(test)]
mod tests {
    use super::solve;
    pub(super) fn check(task: &str, expected: &str) {
        assert_eq!(solve(task).as_deref(), Some(expected), "{task}");
    }
    pub(super) fn decline(task: &str) {
        assert_eq!(solve(task), None, "{task}");
    }
}
