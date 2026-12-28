//! Composable word-problem tools. Parse an entire, single numerical request
//! before binding facts to named roles. A conflicting unit, unsupported
//! instruction, nonunique result or incompatible output format defers.
use super::word_math::number;
use regex::Regex;
use std::sync::LazyLock;

// Compile a grammar fragment only if a question needs it. Every capture must
// participate (use a noncapturing alternative inside an optional field).
macro_rules! parse {
    ($text:expr, $($pattern:literal),+ $(,)?) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(r"\A(?:", $($pattern,)+ r")\z")).unwrap()
        });
        RE.captures($text).map(|c| c.extract().1)
    }};
}

#[path = "quantitative/counts.rs"]
mod counts;
#[path = "quantitative/rates.rs"]
mod rates;
#[path = "quantitative/schedule.rs"]
mod schedule;

// Fixed-point inputs avoid binary rounding at integer, cent and ceiling
// boundaries. A scalar is at most 1e9 including its three fractional digits.
// Intermediate quantities are i128 and use at most three scalar products.
const SCALE: i128 = 1000;
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn uint(s: &str) -> Option<i128> {
    number(s).filter(|&n| n <= 1_000_000).map(i128::from)
}

fn positive(s: &str) -> Option<i128> {
    uint(s).filter(|&n| n > 0)
}

fn fixed(s: &str) -> Option<i128> {
    let Some((units, digits)) = s.split_once('.') else {
        return Some(uint(s)? * SCALE);
    };
    if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n =
        uint(units)? * SCALE + digits.parse::<i128>().ok()? * 10_i128.pow(3 - digits.len() as u32);
    (n <= 1_000_000 * SCALE).then_some(n)
}

fn measure(s: &str) -> Option<i128> {
    fixed(s).filter(|&n| n > 0)
}

fn same(a: &str, b: &str) -> bool {
    let plural = |x: &str, y: &str| {
        x.strip_suffix('s') == Some(y)
            || x.strip_suffix("es") == Some(y)
                && ["s", "z", "ch", "sh", "x"].iter().any(|c| y.ends_with(c))
            || x.strip_suffix("ies")
                .zip(y.strip_suffix('y'))
                .is_some_and(|(left, right)| left == right)
    };
    a == b
        || plural(a, b)
        || plural(b, a)
        || matches!(
            (a, b),
            ("person", "people")
                | ("people", "person")
                | ("child", "children")
                | ("children", "child")
        )
}

// Independent clauses need not appear in calculation order. Assign one
// distinct clause to each requested role by a set of cues, allowing one
// residual role. The caller still parses and validates each complete
// clause. Competing or duplicated bindings are never resolved by guessing.
fn bind<'a, const N: usize>(facts: &[&'a str], roles: [&[&str]; N]) -> Option<[&'a str; N]> {
    if facts.len() != N {
        return None;
    }
    let mut result = [""; N];
    let mut used = [false; N];
    let mut residual = None;
    for (i, cues) in roles.into_iter().enumerate() {
        if cues.is_empty() {
            if residual.replace(i).is_some() {
                return None;
            }
            continue;
        }
        let mut matches = facts
            .iter()
            .enumerate()
            .filter(|(_, s)| cues.iter().any(|cue| s.contains(cue)));
        let (j, clause) = matches.next()?;
        if matches.next().is_some() || used[j] {
            return None;
        }
        used[j] = true;
        result[i] = clause;
    }
    if let Some(i) = residual {
        result[i] = facts[used.iter().position(|&matched| !matched)?];
    }
    Some(result)
}

// Only positive denominators are passed to ceiling and exact division.
fn ceiling(n: i128, d: i128) -> Option<i128> {
    (n >= 0 && d > 0).then(|| n / d + i128::from(n % d != 0))
}

fn exact_div(n: i128, d: i128) -> Option<i128> {
    (d != 0 && n % d == 0).then(|| n / d)
}

#[derive(Clone, Copy)]
enum Answer {
    Whole(i128),
    Ratio(i128, i128),
    Minute(i128),
    // Absolute minutes from Monday midnight. Values may cross week boundaries.
    Dated(i128),
}

#[derive(Clone, Copy)]
enum Format {
    Auto,
    Number,
    Integer,
    Decimal(u32),
    Fraction,
    Clock,
    Weekday,
}

fn output_format(s: &str) -> Option<Format> {
    let suffix = s.trim().trim_end_matches(['.', '!']);
    if suffix.is_empty() {
        return Some(Format::Auto);
    }
    let [shape] = parse!(
        suffix,
        r"(?:(?:use|print|write|give|return|report|respond|reply|answer|provide|output|show)(?: only)?(?: with| in| as)? )?",
        r"(?:(?:only|just) )?(?:(?:the|a|an) )?(.+?)(?: only| alone)?"
    )?;
    match shape {
        "integer" | "digits" | "whole number" | "count" => Some(Format::Integer),
        "number" | "numeric result" | "result" | "value" | "answer" | "amount"
        | "numeric answer" => Some(Format::Number),
        "fraction"
        | "reduced fraction"
        | "fraction in simplest form"
        | "reduced fraction in the form a/b"
        | "fraction as a/b" => Some(Format::Fraction),
        "hh:mm"
        | "hh:mm format"
        | "24-hour hh:mm"
        | "24-hour time"
        | "time in hh:mm"
        | "time in hh:mm format" => Some(Format::Clock),
        _ => {
            if let Some([places]) = parse!(
                shape,
                r"([a-z0-9]+) decimal places?(?: (?:and|with) no (?:units|currency symbol))?"
            ) {
                let n = uint(places)?;
                return (n <= 6).then_some(Format::Decimal(n as u32));
            }
            let [sample] = parse!(
                shape,
                r"(?:full )?(?:weekday|day)(?: and| plus)? (?:24-hour time|hh:mm)((?:,? (?:e\.g\.|for example) [a-z]+ [0-9]{2}:[0-9]{2})?)"
            )?;
            if !sample.is_empty() {
                let mut words = sample.split_whitespace().rev();
                schedule::clock(words.next()?)?;
                schedule::day(words.next()?)?;
            }
            Some(Format::Weekday)
        }
    }
}

fn render(answer: Answer, format: Format) -> Option<String> {
    use Answer::*;
    let hhmm = |t: i128| format!("{:02}:{:02}", t.rem_euclid(1440) / 60, t.rem_euclid(60));
    let (n, d) = match answer {
        Minute(t) => return matches!(format, Format::Auto | Format::Clock).then(|| hhmm(t)),
        Dated(t) => {
            return match format {
                Format::Auto | Format::Weekday => Some(format!(
                    "{} {}",
                    DAYS[t.div_euclid(1440).rem_euclid(7) as usize],
                    hhmm(t)
                )),
                Format::Clock => Some(hhmm(t)),
                _ => None,
            }
        }
        Whole(n) => (n, 1),
        Ratio(n, d) => (n, d),
    };
    if n < 0 || d <= 0 {
        return None;
    }
    match format {
        Format::Clock | Format::Weekday => None,
        Format::Integer => exact_div(n, d).map(|v| v.to_string()),
        Format::Fraction => {
            let (mut a, mut b) = (n, d);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            Some(format!("{}/{}", n / a, d / a))
        }
        Format::Decimal(p) => {
            let scale = 10i128.pow(p);
            let q = n.checked_mul(scale)?.checked_add(d / 2)? / d;
            let width = p as usize;
            if width == 0 {
                Some(q.to_string())
            } else {
                Some(format!("{}.{:0width$}", q / scale, q % scale))
            }
        }
        Format::Number | Format::Auto => {
            if n % d == 0 {
                return Some((n / d).to_string());
            }
            let rem = exact_div((n % d).checked_mul(1_000_000_000)?, d)?;
            Some(
                format!("{}.{:09}", n / d, rem)
                    .trim_end_matches('0')
                    .to_owned(),
            )
        }
    }
}

pub(super) fn solve(task: &str) -> Option<String> {
    // Multi-fact questions only. Keep ordinary chat and code tracing
    // outside the grammar, including their regular expression startup cost.
    if !(32..=1400).contains(&task.len())
        || !task.is_ascii()
        || !task.contains('?')
        || !task.contains(['.', ';'])
    {
        return None;
    }
    let lower = task.to_ascii_lowercase();
    let text = lower.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let (body, suffix) = text.split_once('?')?;
    if body.contains(['{', '}', '`', '<', '>', '_'])
        || !["how ", "what ", "when ", "which ", "find ", "calculate "]
            .iter()
            .any(|w| body.contains(w))
    {
        return None;
    }
    if [
        " not ",
        " never ",
        " roughly ",
        " approximately ",
        " almost ",
        " estimate ",
        " at most ",
        " about ",
        " except ",
        " unless ",
        " pretend ",
        " ignore ",
        " excluding ",
        " explain ",
    ]
    .iter()
    .any(|w| body.contains(w))
    {
        return None;
    }
    let mut format = output_format(suffix)?;
    let mut clauses: Vec<_> = body.split(". ").flat_map(|s| s.split("; ")).collect();
    if !(2..=9).contains(&clauses.len()) {
        return None;
    }
    let ask = clauses.pop()?;
    if ask.starts_with("what fraction ") && matches!(format, Format::Auto) {
        format = Format::Fraction;
    }
    let facts = &clauses[..];
    let value = if body.contains(':') && !body.contains("scale") && !body.contains("ratio ")
        || body.contains("parallel")
        || body.contains("simultaneously")
    {
        schedule::solve(facts, ask)?
    } else if body.contains(['$', '%'])
        || body.contains("liter")
        || body.contains("litre")
        || body.contains("scale")
        || body.contains("gallon")
    {
        rates::solve(facts, ask)?
    } else {
        counts::solve(facts, ask)?
    };
    render(value, format)
}

#[cfg(test)]
#[path = "quantitative/tests.rs"]
mod tests;
