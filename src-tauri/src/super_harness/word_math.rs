//! Small, closed grammars for common word problems. Parse the complete request,
//! including any answer format, and fall through on unsupported assumptions.
use regex::Regex;
use std::sync::LazyLock;

// All captures are mandatory. Keep alternatives inside a capture or a
// non-capturing group so that the returned fields have fixed positions.
macro_rules! fields {
    ($input:expr, $($pattern:literal),+ $(,)?) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(r"\A(?:", $($pattern,)+ r")\z")).unwrap()
        });
        RE.captures($input).map(|c| c.extract().1)
    }};
}

pub(super) fn number(s: &str) -> Option<u64> {
    const SMALL: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    if s.bytes().all(|ch| ch.is_ascii_digit()) {
        return s.parse().ok();
    }
    let small = |word| SMALL.iter().position(|&v| v == word).map(|i| i as u64);
    if let Some(n) = small(s) {
        return Some(n);
    }
    let (tens, ones) = match s.split_once(['-', ' ']) {
        Some((t, n)) => (t, small(n).filter(|v| (1..=9).contains(v))?),
        None => (s, 0),
    };
    Some((TENS.iter().position(|&v| v == tens)? as u64 + 2) * 10 + ones)
}

// Join compound cardinals before parsing quantities. Do not convert arbitrary
// lists ("one and two") or hyphens that could be subtraction.
fn cardinals(text: &str) -> std::borrow::Cow<'_, str> {
    static COMPOUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety) ",
            r"(?:one|two|three|four|five|six|seven|eight|nine)\b"
        ))
        .unwrap()
    });
    COMPOUND.replace_all(text, |c: &regex::Captures<'_>| c[0].replace(' ', "-"))
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Default,
    Number,
    Integer,
    Time,
    Dollars,
    Minutes,
    YesNo,
}

fn request(text: &str) -> (&str, Format) {
    let body = text.strip_suffix(['.', '?']).unwrap_or(text);
    // The output clause must be the entire suffix. A comma inside it (e.g.
    // "number, no units") must not hide another instruction.
    for (i, _) in body.rmatch_indices(['.', '?', ',', ';']) {
        if let Some([kind, modifier]) = fields!(
            body[i + 1..].trim_start(),
            r"(?:(?:reply|answer|respond|return|output|give|write|provide)(?: only)?(?: with| in| as)? )?",
            r"(?:(?:just|only) )?(?:the |a |an )?(?:single |final )?",
            r"(number|integer|digits|count|score|numeric (?:answer|value)|(?:amount|price)(?: in dollars)?|",
            r"minutes|number of minutes|yes or no|yes/no|(?:24[- ]hour )?time",
            r"(?: (?:in|as) hh:mm(?: format)?)?|hh:mm(?: format)?)(?: only| alone)?",
            r"((?:,? (?:without (?:a )?currency symbol|no currency symbol|without units|no units|and nothing else|no explanation))?)"
        ) {
            let format = match kind {
                "integer" | "digits" | "count" => Format::Integer,
                "amount in dollars" | "price in dollars" => Format::Dollars,
                "minutes" | "number of minutes" => Format::Minutes,
                "yes or no" | "yes/no" => Format::YesNo,
                s if s.contains("time") || s.starts_with("hh:mm") => Format::Time,
                _ => Format::Number,
            };
            if modifier.contains("currency") {
                if !body[..i].contains('$') {
                    break;
                }
                if matches!(format, Format::Time | Format::YesNo | Format::Minutes) {
                    break;
                }
                // Retain an integer-only instruction even for money.
                if format != Format::Integer {
                    return (body[..i].trim_end(), Format::Dollars);
                }
            }
            return (body[..i].trim_end(), format);
        }
        if body.as_bytes()[i] != b',' {
            break;
        }
    }
    (body, Format::Default)
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 512 || !task.is_ascii() {
        return None;
    }
    let lower = task.to_ascii_lowercase();
    if !lower.contains([':', '$', '%'])
        && ![
            "many",
            "minimum",
            "remainder",
            "average",
            "mean",
            "median",
            "ratio",
            "score",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return None;
    }
    let text = lower.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let text = cardinals(&text);
    let (body, format) = request(&text);
    let body = body.strip_prefix("if ").unwrap_or(body);
    if body.contains(':') && !body.contains("ratio of ") {
        return time(body, format);
    }
    if body.contains('$') {
        return money(body, format);
    }
    if !matches!(format, Format::Default | Format::Number | Format::Integer) {
        return None;
    }
    if body.contains("average") || body.contains("mean") || body.contains("median") {
        let value = statistics(body)?;
        return (format != Format::Integer || value.bytes().all(|b| b.is_ascii_digit()))
            .then_some(value);
    }
    if body.contains("ratio of ") {
        return ratio(body).map(|n| n.to_string());
    }
    if body.contains("both") || body.contains("neither") {
        return sets(body).map(|n| n.to_string());
    }
    if let Some([total, divisor]) = fields!(
        body,
        r"(?:what is |find )?the remainder (?:when |of )([a-z0-9-]+) (?:is )?",
        r"(?:divided by|dividing by|modulo) ([a-z0-9-]+)"
    ) {
        return Some(number(total)?.checked_rem(number(divisor)?)?.to_string());
    }
    let (fact, question) = body.split_once(['.', ','])?;
    if let Some(query) = question.strip_prefix(" what is the minimum number of ") {
        return capacity(fact, query).map(|n| n.to_string());
    }
    let query = question.strip_prefix(" how many ")?;
    shares(fact, query)
        .or_else(|| capacity(fact, query))
        .or_else(|| packs(fact, query))
        .or_else(|| proportional(fact, query))
        .or_else(|| change(fact, query))
        .map(|n| n.to_string())
}

fn clock(s: &str) -> Option<u64> {
    let (hours, minutes) = s.split_once(':')?;
    if !(1..=2).contains(&hours.len()) || minutes.len() != 2 {
        return None;
    }
    let h = hours.parse::<u64>().ok()?;
    let m = minutes.parse::<u64>().ok()?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn duration(s: &str) -> Option<u64> {
    let words = s.split(' ').collect::<Vec<_>>();
    match words.as_slice() {
        [n, "minute" | "minutes" | "min" | "mins"] => number(n),
        [n, "hour" | "hours" | "hr" | "hrs"] => number(n)?.checked_mul(60),
        [h, "hour" | "hours", m, "minute" | "minutes"]
        | [h, "hour" | "hours", "and", m, "minute" | "minutes"] => {
            number(h)?.checked_mul(60)?.checked_add(number(m)?)
        }
        _ => None,
    }
}

const DAY: u64 = 24 * 60;

fn show_clock(minutes: u64) -> String {
    format!("{:02}:{:02}", minutes % DAY / 60, minutes % 60)
}

fn elapsed(body: &str) -> Option<u64> {
    let (from, to, day) = if let Some([rel, from, end, to, day]) = fields!(
        body,
        r"how many minutes (?:are there |are |elapse )?(between|from) ([0-9:]+) ",
        r"(and|to|until) ([0-9:]+)((?: (?:the )?(?:next|following) day)?)"
    ) {
        if !matches!((rel, end), ("between", "and") | ("from", "to" | "until")) {
            return None;
        }
        (from, to, day)
    } else {
        let (facts, question) = body.rsplit_once(". ").or_else(|| body.rsplit_once(", "))?;
        let [thing] = fields!(
            question,
            r"(?:how many minutes (?:is|was|does|did)|how long (?:is|was|does|did)) ",
            r"(?:the |this )?([a-z]+)(?: take| last)?(?: in minutes)?"
        )?;
        if question.starts_with("how long") && !question.ends_with("in minutes") {
            return None;
        }
        let facts = if let Some((facts, zone)) = facts.rsplit_once(". ") {
            let [_] = fields!(
                zone,
                r"(both|all) (?:stations|times|locations|clocks) (?:use|are in|share) the same time zone"
            )?;
            facts
        } else {
            facts
        };
        let [event, from, to, day] = fields!(
            facts,
            r"(?:a|an|the|my|our) (?:last |first )?([a-z]+) ",
            r"(?:(?:starts|started|begins|began|leaves|left|departs|departed) at |(?:runs|lasts|went) from )",
            r"([0-9:]+) (?:and (?:ends|ended|finishes|finished|arrives|arrived) at|to|until) ",
            r"([0-9:]+)((?: (?:the )?(?:next|following) day)?)"
        )?;
        if thing != event
            && !matches!(
                thing,
                "it" | "trip" | "journey" | "ride" | "duration" | "flight"
            )
        {
            return None;
        }
        (from, to, day)
    };
    let end = clock(to)? + if day.is_empty() { 0 } else { DAY };
    end.checked_sub(clock(from)?)
}

// Each interval belongs to a distinct participant. Accumulate the common
// half-open interval, never a sum of pairwise overlaps.
fn overlap(body: &str) -> Option<u64> {
    let (facts, query) = body.rsplit_once(". ")?;
    let [who] = fields!(
        query,
        r"(?:for )?how many minutes (?:are|were) (both|they(?: all| both)?|all(?: [a-z0-9-]+)?) ",
        r"(?:free|available)(?: together| at the same time| simultaneously)?"
    )?;
    let facts = if let Some(rest) = facts.strip_prefix("on ") {
        let (day, facts) = rest.split_once(", ")?;
        if !matches!(
            day,
            "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday"
        ) {
            return None;
        }
        facts
    } else {
        facts
    };
    let facts = facts
        .replace(", and ", ", ")
        .replace(" and ", ", ")
        .replace(". ", ", ");
    let mut people = Vec::new();
    let (mut lo, mut hi) = (0, DAY);
    for clause in facts.split(", ") {
        let [actor, state, from, to] = fields!(
            clause,
            r"([a-z]+) ((?:(?:is |was )?(?:free|available) )?)from ([0-9:]+) (?:to|until) ([0-9:]+)"
        )?;
        let (a, b) = (clock(from)?, clock(to)?);
        if b < a || (state.is_empty() && people.is_empty()) || people.contains(&actor) {
            return None;
        }
        people.push(actor);
        lo = lo.max(a);
        hi = hi.min(b);
    }
    let n = people.len() as u64;
    let asked = match who {
        "both" | "they both" => 2,
        "they" | "they all" | "all" => n,
        _ => number(who.strip_prefix("all ")?)?,
    };
    (n >= 2 && n == asked).then(|| hi.saturating_sub(lo))
}

fn schedule(body: &str, format: Format) -> Option<String> {
    let [event, span, first, now, question] = fields!(
        body,
        r"(?:a|the|an) ([a-z]+) (?:runs|leaves|departs|arrives|comes) every ([a-z0-9 -]+)",
        r",? (?:starting (?:at|from)|from|beginning at) ([0-9:]+)[.,] ",
        r"(?:i (?:reach|arrive at) the (?:stop|station|platform) at|it is(?: now)?|it's(?: now)?) ([0-9:]+)[.,] ",
        r"([a-z -]+)"
    )?;
    let [item] = fields!(
        question,
        r"(?:(?:when|what time) (?:is|does)|how many minutes (?:until|to)) the next ([a-z]+)",
        r"(?: depart| arrive| leave| come)?"
    )?;
    let departure = body.contains(" departs ") || body.contains(" leaves ");
    if item != event
        && !(departure && item == "departure")
        && !(body.contains(" arrives ") && item == "arrival")
    {
        return None;
    }
    if (departure && (question.ends_with(" arrive") || question.ends_with(" come")))
        || (!departure && (question.ends_with(" depart") || question.ends_with(" leave")))
    {
        return None;
    }
    let step = duration(span).filter(|n| (1..DAY).contains(n))?;
    let start = clock(first)?;
    let now = clock(now)?;
    let delta = now.checked_sub(start)?;
    // At an exact departure, "next" may include or exclude the current one.
    if delta.is_multiple_of(step) {
        return None;
    }
    let wait = step - delta % step;
    if question.starts_with("how many") {
        return (format != Format::Time).then(|| wait.to_string());
    }
    (matches!(format, Format::Time | Format::Default) && now + wait < DAY)
        .then(|| show_clock(now + wait))
}

// Offset is signed relative to the two named clocks. Bind both ends
// explicitly so swapping the source and destination reverses the shift.
fn convert_clock(body: &str) -> Option<String> {
    let (relation, request) = body.split_once(". ")?;
    let [first, gap, direction, second] = fields!(
        relation,
        r"([a-z]+)'s clock is (?:always )?([a-z0-9 -]+) (ahead of|behind) ([a-z]+)'s(?: clock)?"
    )?;
    let (base, from, to, elapsed) = if let Some([base, from, to]) = fields!(
        request,
        r"it is ([0-9:]+) on ([a-z]+)'s clock[.,] what time is it on ([a-z]+)'s clock"
    ) {
        (base, from, to, 0)
    } else {
        let [event, base, from, span, asked, to] = fields!(
            request,
            r"(?:a|an|the) ([a-z]+) (?:starts|begins) at ([0-9:]+) on ([a-z]+)'s clock and lasts (?:for )?([a-z0-9 -]+)[.,] ",
            r"(?:what time|when) (?:will|does) (?:the )?([a-z]+) (?:end|finish) on ([a-z]+)'s clock"
        )?;
        if asked != event && asked != "it" {
            return None;
        }
        (base, from, to, duration(span)? % DAY)
    };
    if first == second || !((first == from && second == to) || (second == from && first == to)) {
        return None;
    }
    let offset = duration(gap)? % DAY;
    let earlier = (direction == "ahead of") == (from == first);
    Some(show_clock(
        clock(base)? + elapsed + if earlier { DAY - offset } else { offset },
    ))
}

fn time(body: &str, format: Format) -> Option<String> {
    if format == Format::YesNo {
        let [facts, people, amount] = fields!(
            body,
            r"([a-z0-9:, .-]+\. )are ([a-z0-9 -]+) for at least ([a-z0-9-]+) minutes"
        )?;
        let question = format!("{facts}how many minutes are {people}");
        return Some(
            if overlap(&question)? >= number(amount)? {
                "yes"
            } else {
                "no"
            }
            .into(),
        );
    }
    if format == Format::Dollars {
        return None;
    }
    if body.contains(" every ") {
        return schedule(body, format);
    }
    if format != Format::Time {
        if let Some(minutes) = elapsed(body).or_else(|| overlap(body)) {
            return Some(minutes.to_string());
        }
    }
    if !matches!(format, Format::Default | Format::Time) {
        return None;
    }
    if body.contains("'s clock") {
        return convert_clock(body);
    }
    // A statement about an upcoming event needs a question or a time request.
    let (base, span, earlier) = if let Some([span, dir, t]) = fields!(
        body,
        r"what time (?:is|will it be|was it) ([a-z0-9 -]+) (before|after) ([0-9:]+)"
    ) {
        (t, span, dir == "before")
    } else if let Some([t, span]) = fields!(
        body,
        r"(?:it is|it's|the time is) (?:now )?([0-9:]+)(?: now)?[.,] ",
        r"what time was it ([a-z0-9 -]+) ago"
    ) {
        (t, span, true)
    } else if let Some([t, span]) = fields!(
        body,
        r"(?:it is|it's|the time is) (?:now )?([0-9:]+)(?: now)?[.,] ",
        r"what time will it be in ([a-z0-9 -]+)"
    ) {
        (t, span, false)
    } else if let Some([t, span, question]) = fields!(
        body,
        r"(?:it is|it's|the time is) (?:now )?([0-9:]+)(?: now)?[.,] ",
        r"(?:a|the|my) (?:meeting|class|show|movie|event|train|bus|flight) ",
        r"(?:starts|begins|leaves|departs) in ([a-z0-9 -]+)",
        r"((?:\. what time does it (?:start|begin|leave|depart))?)"
    ) {
        if question.is_empty() && format != Format::Time {
            return None;
        }
        (t, span, false)
    } else if let Some([t, span]) = fields!(
        body,
        r"(?:a|an|the|my) [a-z]+ (?:ends|finishes|ended|finished) at ([0-9:]+) ",
        r"and (?:lasts|lasted) (?:for )?([a-z0-9 -]+)[.,] (?:what time|when) (?:does|did) it (?:start|begin)"
    ) {
        (t, span, true)
    } else {
        let [t, span, question] = fields!(
            body,
            r"(?:a|an|the|my|our) [a-z]+ ",
            r"(?:starts|begins|started|began) at ([0-9:]+) and (?:lasts|lasted|runs) (?:for )?([a-z0-9 -]+)",
            r"((?:[.,] (?:what time|when) (?:does|did|will) it (?:end|finish))?)"
        )?;
        if question.is_empty() && format != Format::Time {
            return None;
        }
        (t, span, false)
    };
    let offset = duration(span)? % DAY;
    let result = (clock(base)? + if earlier { DAY - offset } else { offset }) % DAY;
    Some(show_clock(result))
}

// Inclusion-exclusion over two sets. Check the complete contingency
// table, including the empty cell, before trusting any result.
fn sets(body: &str) -> Option<u64> {
    let (facts, query) = body.rsplit_once(". how many ")?;
    let [total, group, a, verb, first, b, other, second, common, both] = fields!(
        facts,
        r"(?:of |out of |among |in a group of |in a class of )([a-z0-9-]+) ([a-z]+), ",
        r"([a-z0-9-]+) ([a-z]+) ([a-z]+),? and ([a-z0-9-]+) ([a-z]+) ([a-z]+)",
        r"(?:\. |, and |, | and )([a-z0-9-]+) ([a-z]+) both(?: games| sports| subjects| languages)?"
    )?;
    if first == second
        || verb != other
        || verb != both
        || !matches!(
            verb,
            "like"
                | "play"
                | "study"
                | "speak"
                | "take"
                | "own"
                | "have"
                | "prefer"
                | "read"
                | "use"
                | "enjoy"
        )
    {
        return None;
    }
    let query = query
        .strip_prefix(group)
        .and_then(|q| q.strip_prefix(' '))
        .unwrap_or(query);
    let which = query.strip_prefix(verb)?.strip_prefix(' ')?;
    let (total, a, b, common) = (number(total)?, number(a)?, number(b)?, number(common)?);
    let left = a.checked_sub(common)?;
    let right = b.checked_sub(common)?;
    let union = left.checked_add(b)?;
    let neither = total.checked_sub(union)?;
    match which {
        "neither" | "neither game" | "neither sport" | "neither subject" | "neither language" => {
            Some(neither)
        }
        "exactly one" | "exactly one of the two" | "only one" => left.checked_add(right),
        "at least one" | "at least one of the two" | "one or both" => Some(union),
        _ => match which
            .strip_prefix("only ")
            .or_else(|| which.strip_suffix(" only"))?
        {
            item if item == first => Some(left),
            item if item == second => Some(right),
            _ => None,
        },
    }
}

fn ratio(body: &str) -> Option<u64> {
    let (facts, query) = body
        .rsplit_once(". how many ")
        .or_else(|| body.rsplit_once(", how many "))?;
    let [x, y, a, b, count, kind] = fields!(
        facts,
        r"(?:the )?ratio of ([a-z]+) to ([a-z]+) is ([a-z0-9-]+)(?::| to )([a-z0-9-]+)",
        r"(?:\. |, )(?:if )?there are ([a-z0-9-]+) (in total|[a-z]+(?: in total| altogether)?)"
    )?;
    let [asked] = fields!(query, r"([a-z]+) (?:are there|are needed)")?;
    let (a, b, count) = (number(a)?, number(b)?, number(count)?);
    if a == 0 || b == 0 || x == y {
        return None;
    }
    let denominator = if kind == x {
        a
    } else if kind == y {
        b
    } else if matches!(
        kind,
        "items in total"
            | "items altogether"
            | "objects in total"
            | "people in total"
            | "in total"
            | "altogether"
    ) {
        a.checked_add(b)?
    } else {
        return None;
    };
    let parts = if asked == x {
        a
    } else if asked == y {
        b
    } else {
        return None;
    };
    scale(count, parts, denominator)
}

// Require an exact integral yield. Partial objects and rounding conventions
// are domain-specific, so they are left to the model.
fn scale(count: u64, amount: u64, per: u64) -> Option<u64> {
    let scaled = count.checked_mul(amount)?;
    (scaled.checked_rem(per)? == 0).then_some(scaled / per)
}

fn proportional(fact: &str, query: &str) -> Option<u64> {
    let [people, amt, unit, ingredient] = fields!(
        fact,
        r"(?:one|a|the|my) (?:recipe|batch|portion|meal)(?: of [a-z]+)? ",
        r"(?:serves|feeds) ([a-z0-9-]+)(?: people)? and (?:calls for|uses|needs|requires) ",
        r"([a-z0-9-]+) ([a-z]+)((?: of [a-z]+)?)"
    )?;
    let [asked, product, count] = fields!(
        query,
        r"([a-z]+)((?: of [a-z]+)?) (?:do (?:i|we) need|are needed) ",
        r"(?:to (?:serve|feed)|for) ([a-z0-9-]+)(?: people)?(?: the same portion each| at the same rate)?"
    )?;
    if unit != asked || (!product.is_empty() && ingredient != product) {
        return None;
    }
    scale(number(count)?, number(amt)?, number(people)?)
}

fn statistics(body: &str) -> Option<String> {
    let (facts, query) = body.rsplit_once(". ")?;
    let [list, count] = fields!(
        facts,
        r"(?:(?:the |my |our )?(?:scores|numbers|values|grades) (?:are|were)|[a-z]+ (?:earned|scored|got)) ",
        r"([a-z0-9, -]+?)(?: points)?((?: on [a-z0-9-]+ (?:tests|quizzes|assignments|exams))?)"
    )?;
    let list = list.replace(", and ", ", ").replace(" and ", ", ");
    let values = list.split(", ").map(number).collect::<Option<Vec<_>>>()?;
    let n = values.len() as u64;
    if n < 2 || (!count.is_empty() && number(count.split_whitespace().nth(1)?)? != n) {
        return None;
    }
    if let Some([stat]) = fields!(
        query,
        r"(?:what is|find|calculate) (?:the |their )?(mean|average|median)(?: score)?"
    ) {
        let normalized = values
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        return super::exact::solve(&format!("{stat} of {normalized}"));
    }
    let [ordinal, target] = fields!(
        query,
        r"what (?:score|number)(?: on (?:a |the )?([a-z0-9-]+),? (?:equally weighted )?(?:test|quiz|assignment|exam))",
        r" (?:would give (?:me|us|him|her|them)|is needed (?:for|to get)) an average of (?:exactly )?([a-z0-9-]+)"
    )?;
    let next = match ordinal {
        "next" => n + 1,
        _ => {
            [
                "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
                "ninth", "tenth",
            ]
            .iter()
            .position(|s| *s == ordinal)? as u64
                + 1
        }
    };
    if next != n + 1 {
        return None;
    }
    let sum = values.into_iter().try_fold(0_u64, u64::checked_add)?;
    Some(
        number(target)?
            .checked_mul(next)?
            .checked_sub(sum)?
            .to_string(),
    )
}

// Prices are exact decimal dollars. Reject fractional cents instead of
// guessing whether or where a merchant rounds.
fn money(body: &str, format: Format) -> Option<String> {
    if matches!(format, Format::Time | Format::Minutes | Format::YesNo) {
        return None;
    }
    let (facts, query) = body.rsplit_once(". ")?;
    let result = if facts.contains('%') {
        let [tax] = fields!(
            query,
            r"(?:what is (?:the |its )?(?:final |new |sale |total )?(?:price|cost)|how much (?:does it cost|do i pay))",
            r"(?: in dollars)?((?: before tax)?)"
        )?;
        if !tax.is_empty() && facts.contains("tax") {
            return None;
        }
        // Convert active and passive price changes to a common ordered list.
        let (base, changes) = if let Some([op, base, steps]) = fields!(
            facts,
            r"(?:a|an|the) [a-z]+ (raises|increases|lowers|reduces|cuts) the price of (?:a|an|the) ",
            r"\$([0-9.]+) [a-z]+ by ([a-z0-9% ,.-]+)"
        ) {
            let change = if matches!(op, "raises" | "increases") {
                "increased"
            } else {
                "reduced"
            };
            (base, format!("{change} by {steps}"))
        } else {
            let [base, changes] = fields!(
                facts,
                r"(?:(?:a|an|the) [a-z]+ (?:costs|is priced at)|(?:the )?(?:original )?price is) ",
                r"\$([0-9.]+)(?:\. it is | and is |,? then | with )([a-z0-9% ,.-]+)"
            )
            .or_else(|| {
                fields!(
                    facts,
                    r"(?:a|an|the) \$([0-9.]+) [a-z]+ is ([a-z0-9% ,.-]+)"
                )
            })?;
            (base, changes.to_owned())
        };
        let mut price = base.to_string();
        let changes = changes
            .replace(", then ", " then ")
            .replace(" and then ", " then ");
        for change in changes.split(" then ") {
            let (pct, add) = if let Some([op, pct]) = fields!(
                change,
                r"(?:is )?(discounted|reduced|increased|raised|marked up|marked down) (?:by )?([a-z0-9-]+)%"
            ) {
                (pct, matches!(op, "increased" | "raised" | "marked up"))
            } else {
                let [pct, op] = fields!(
                    change,
                    r"(?:a |an |takes |applies (?:a |an )?)?([a-z0-9-]+)% (off|discount|increase|markup|tax|sales tax)(?: the new price)?"
                )?;
                (
                    pct,
                    matches!(op, "increase" | "markup" | "tax" | "sales tax"),
                )
            };
            let factor = if add {
                100_u64.checked_add(number(pct)?)?
            } else {
                100_u64.checked_sub(number(pct)?)?
            };
            price = format!("{price} * {factor} / 100");
        }
        super::exact::solve(&price)?
    } else {
        let [service, base, rate, interval, units, rounding] = fields!(
            facts,
            r"(?:a|an|the) ((?:[a-z]+ ){0,2}[a-z]+) costs \$([0-9.]+)(?: to start| upfront| initially)? ",
            r"plus \$([0-9.]+) (?:for every|per|for each) ([a-z0-9-]+) (minutes|hours)",
            r"((?: or (?:part|fraction) thereof| or part of [a-z0-9-]+ [a-z]+)?)"
        )?;
        let [amount, unit, requested] = fields!(
            query,
            r"(?:how many dollars|how much) does (?:a|an) ([a-z0-9]+)[- ](minute|hour) ([a-z]+) cost(?: in dollars)?"
        )?;
        if !service.split_whitespace().any(|s| s == requested)
            && !(matches!(requested, "ride" | "trip")
                && matches!(
                    service,
                    "bike rental" | "scooter rental" | "cab" | "taxi" | "taxi ride"
                ))
        {
            return None;
        }
        if let Some(part) = rounding.strip_prefix(" or part of ") {
            if part != format!("{interval} {units}") {
                return None;
            }
        }
        let total = duration(&format!("{amount} {unit}"))?;
        let size = duration(&format!("{interval} {units}")).filter(|v| *v > 0)?;
        if rounding.is_empty() && !total.is_multiple_of(size) {
            return None;
        }
        super::exact::solve(&format!("{base} + {rate} * {}", total.div_ceil(size)))?
    };
    let places = result.split_once('.').map_or(0, |(_, f)| f.len());
    (!result.contains('/') && places <= 2 && (format != Format::Integer || places == 0))
        .then_some(result)
}

fn shares(fact: &str, query: &str) -> Option<u64> {
    let [total, items, how, count, equal, recipients, whole] = fields!(
        fact,
        r"(?:there are |we have |i have )?([0-9a-z-]+) ([a-z]+) ",
        r"((?:(?:are|were|will be) )?(?:(?:equally|evenly) )?",
        r"(?:split|shared|divided|distributed)(?: equally| evenly)? )",
        r"(?:among|between|into) ([0-9a-z-]+) ((?:equal )?)([a-z]+)",
        r"((?: with no cutting| without cutting| without splitting| in whole pieces| as whole items)?)"
    )?;
    if !how.contains("equally") && !how.contains("evenly") && equal.is_empty() {
        return None;
    }
    let total = number(total)?;
    let count = number(count)?;
    let remainder = total.checked_rem(count)?;
    // A split of e.g. cakes or liters can use fractions. Require an explicit
    // whole-item constraint or a discrete count for a non-exact split.
    if remainder != 0
        && whole.is_empty()
        && !matches!(
            items,
            "people"
                | "students"
                | "children"
                | "kids"
                | "players"
                | "books"
                | "cards"
                | "marbles"
                | "coins"
                | "balls"
                | "tickets"
                | "boxes"
                | "pens"
                | "pencils"
                | "stickers"
        )
    {
        return None;
    }
    let query = query
        .strip_prefix(items)
        .and_then(|q| q.strip_prefix(' '))
        .unwrap_or(query);
    if matches!(
        query,
        "remain"
            | "are left"
            | "are left over"
            | "remain undistributed"
            | "are left undistributed"
            | "are left unshared"
            | "will be left over"
    ) {
        return Some(remainder);
    }
    let [who] = fields!(query, r"does each((?: [a-z]+)?) (?:get|receive)")?;
    if !who.is_empty() && !plural(who.trim_start(), recipients) {
        return None;
    }
    Some(total / count)
}

fn plural(one: &str, many: &str) -> bool {
    matches!((one, many), ("person", "people") | ("child", "children"))
        || matches!(many.strip_prefix(one), Some("s" | "es"))
}

fn capacity(fact: &str, query: &str) -> Option<u64> {
    let [carrier, load, items, per_trip] = fields!(
        fact,
        r"(?:a|an|each|one|the) ([a-z]+) ",
        r"(?:takes|carries|holds|fits|seats|can (?:take|carry|hold|fit|seat|transport)) ",
        r"(?:up to |at most )?([0-9a-z-]+) ([a-z]+)",
        r"((?: per trip| each trip| at a time| in one trip)?)"
    )?;
    let [needed, total, unit] = fields!(
        query,
        r"([a-z]+)(?: at minimum| at least)?(?:(?: are)? (?:needed|required)| do (?:we|i) need| does it take)? ",
        r"(?:for|to (?:move|carry|transport|hold|fit|pack|seat|take|store)) ([0-9a-z-]+) ([a-z]+)"
    )?;
    let transport = matches!(
        carrier,
        "van" | "taxi" | "bus" | "truck" | "car" | "boat" | "elevator" | "lift"
    );
    let valid = if needed == "trips" {
        per_trip.contains("trip") || transport
    } else {
        !per_trip.contains("trip") && plural(carrier, needed)
    };
    if !valid || unit != items {
        return None;
    }
    let load = number(load).filter(|&n| n > 0)?;
    Some(number(total)?.div_ceil(load))
}

fn packs(fact: &str, query: &str) -> Option<u64> {
    if let Some([container, size, items]) = fields!(
        fact,
        r"each ([a-z]+) (?:contains|has) ([0-9a-z-]+) ([a-z]+)"
    ) {
        let [unit, count, containers] = fields!(
            query,
            r"([a-z]+) (?:are there |are )?in ([0-9a-z-]+) ([a-z]+)"
        )?;
        if unit != items || !plural(container, containers) {
            return None;
        }
        return number(count)?.checked_mul(number(size)?);
    }
    let [count, containers, size, items] = fields!(
        fact,
        r"(?:there are |i have |we have )?([0-9a-z-]+) ([a-z]+) ",
        r"(?:with|of|contain|hold|have) ([0-9a-z-]+) ([a-z]+) each"
    )?;
    let [unit] = fields!(
        query,
        r"([a-z]+)(?: are there| do i have| do we have)?(?: in total| altogether| total)?"
    )?;
    if unit != items || containers == items {
        return None;
    }
    number(count)?.checked_mul(number(size)?)
}

fn change(fact: &str, query: &str) -> Option<u64> {
    let [owner, start, items, action, quantity, unit] = fields!(
        fact,
        r"(i|we) (?:have|had) ([a-z0-9-]+) ([a-z]+) and (?:then )?",
        r"(buy|bought|receive|received|give away|gave away|lose|lost|sell|sold) ",
        r"([a-z0-9-]+) ([a-z]+)"
    )?;
    let [asked, who] = fields!(query, r"([a-z]+) do (i|we) have(?: now| left)?")?;
    if owner != who || asked != items || (unit != items && unit != "more") {
        return None;
    }
    let start = number(start)?;
    let quantity = number(quantity)?;
    if matches!(action, "buy" | "bought" | "receive" | "received") {
        start.checked_add(quantity)
    } else {
        start.checked_sub(quantity)
    }
}

#[cfg(test)]
mod tests {
    use super::solve;

    #[test]
    fn whole_items_and_equal_shares() {
        for (task, answer) in [
            ("There are 31 rolls split evenly between five people with no cutting. How many rolls remain? Answer only with a number.", "1"),
            ("Twelve peaches are shared equally among four children. How many peaches does each child get?", "3"),
            ("26 cookies were divided evenly among 6 people without splitting. How many does each person receive?", "4"),
            ("What is the remainder when 50 is divided by seven?", "1"),
            ("A truck carries nine crates per trip. How many trips at minimum to move twenty-eight crates? Reply with just the number.", "4"),
            ("Each box holds 8 balls. How many boxes are needed to pack 24 balls?", "3"),
            ("A bus seats 30 people. How many buses are needed to seat 61 people?", "3"),
            ("A van can carry two parcels per trip. How many trips to carry 18446744073709551615 parcels?", "9223372036854775808"),
            ("We have 7 baskets with 12 pears each. How many pears do we have in total?", "84"),
            ("Each carton contains 6 eggs. How many eggs are in 3 cartons?", "18"),
            ("A taxi carries 4 people. What is the minimum number of trips needed for 9 people?", "3"),
            ("If 19 marbles are shared equally among five children, how many are left over?", "4"),
            ("I had ten plums and then bought six more. How many plums do I have now?", "16"),
            ("We had 22 seats and sold 9 seats. How many seats do we have left?", "13"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(answer), "{task}");
        }
    }

    #[test]
    fn clock_arithmetic() {
        for (task, answer) in [
            ("It is 23:40. A class starts in 45 minutes. Reply with just the time in HH:MM format.", "00:25"),
            ("A movie starts at 17:10 and lasts 2 hours and 5 minutes. When does it finish?", "19:15"),
            ("What time is twenty-five minutes before 00:10?", "23:45"),
            ("It is now 7:03. What time will it be in one hour?", "08:03"),
            ("How many minutes between 05:55 and 08:00? Number only.", "125"),
            ("How many minutes from 15:04 to 16:05?", "61"),
            ("If it is now 00:45, what time was it 1 hour 20 minutes ago?", "23:25"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(answer), "{task}");
        }
    }

    #[test]
    fn intervals_and_recurrences() {
        for (task, answer) in [
            ("How many minutes from 22:36 until 01:10 the following day? Write the integer alone.", "154"),
            ("The bus left at 09:11 and arrived at 10:05. How many minutes did the journey take?", "54"),
            ("A is free from 07:00 to 08:00 and B from 07:30 to 08:20. Are they both free together for at least 30 minutes? Reply yes or no.", "yes"),
            ("Bea's clock is 45 minutes behind Dee's clock. It is 00:20 on Dee's clock. What time is it on Bea's clock?", "23:35"),
            ("A's clock is two hours ahead of B's. A meeting begins at 08:50 on A's clock and lasts one hour. When will it finish on B's clock?", "07:50"),
            ("A concert ended at 00:05 and lasted for one hour and fifteen minutes. When did it start?", "22:50"),
            ("What time will it be twenty two minutes after 13:00? Give only the 24-hour time as HH:MM.", "13:22"),
            ("Bo is free from 12:00 to 15:00 and Di is available from 13:20 to 16:00. How many minutes are both free?", "100"),
            ("On Tuesday, A is free from 11:00 to 12:00, B from 10:30 to 11:20, and C from 11:20 to 14:00. How many minutes are all three available together?", "0"),
            ("A train departs every 12 minutes from 09:05. It is now 09:27. When is the next train? Answer only with HH:MM.", "09:29"),
            ("A ferry leaves every fifteen minutes, starting at 12:10. I reach the stop at 13:22. How many minutes until the next departure?", "3"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(answer), "{task}");
        }
    }

    #[test]
    fn proportions_prices_and_statistics() {
        for (task, answer) in [
            ("A recipe feeds 5 people and uses 200 grams of sugar. How many grams of sugar are needed for 8 people?", "320"),
            ("Among 25 students, 10 study art and 12 study science. Five study both. How many study neither? Write the count only.", "8"),
            ("Out of 60 people, 32 like coffee, and 44 like tea, and 23 like both. How many people like only tea?", "21"),
            ("The ratio of dogs to cats is 2:5. If there are 16 dogs, how many cats are there?", "40"),
            ("The ratio of vans to cars is four to five. There are 36 in total. How many vans are there?", "16"),
            ("The numbers are twelve, 4, 8, and 9. What is their median?", "8.5"),
            ("I scored 45 and 85 on two tests. What score on the next test is needed for an average of 70? Give only the score.", "80"),
            ("A computer costs $1200. It is discounted by 25%, then 8% sales tax. What is the total cost? Answer only with the number, no currency symbol.", "972"),
            ("A store increases the price of an $80 lamp by 10%, then takes 25% off the new price. What is the final price in dollars?", "66"),
            ("A $25 book is 10% off. How much does it cost in dollars?", "22.5"),
            ("A rental costs $2 upfront plus $3 per 20 minutes or part thereof. How much does a 43-minute rental cost?", "11"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(answer), "{task}");
        }
    }

    #[test]
    fn skips_unsafe_or_ambiguous_requests() {
        for task in [
            "A recipe feeds 5 people and uses 200 grams of sugar. How many grams of flour are needed for 8 people?",
            "A recipe feeds zero people and uses 200 grams of sugar. How many grams of sugar are needed for 8 people?",
            "A's clock is 15 minutes behind B's. It is 10:20 on B's clock. What time is it on C's clock?",
            "A boat leaves at 23:30 and arrives at 01:30. How many minutes is the trip?",
            "A train departs every 10 minutes from 09:00. It is now 09:20. When is the next train?",
            "A train departs every zero minutes from 09:00. It is now 09:02. When is the next train?",
            "A is available from 09:00 to 10:00 and A from 10:00 to 11:30. How many minutes are both free?",
            "A is available from 09:00 to 10:00 and B from 10:00 to 11:30. How many minutes are all three free?",
            "The ratio of chairs to tables is 2:3. There are 13 in total. How many chairs are there?",
            "Of 12 students, 10 like math and 6 like art. Two like both. How many like neither?",
            "Of 12 students, 10 like math and 6 like art. Seven like both. How many like neither?",
            "The scores are 7 and 8. What is the average? Integer only.",
            "The scores are 7 and 8. What is the average? Write just the number. Then write the median.",
            "A $15 book is 15% off. What is the final price? Return the integer only.",
            "A $15 book is 115% off. What is the final price?",
            "A $15 book is 15% off. What is the final price? Reply in cents.",
            "A rental costs $4 plus $1 per 10 minutes. How much does a 12-minute rental cost?",
            "What is the remainder when 5 is divided by 0?",
            "What is the remainder when -17 is divided by 5?",
            "18 plums are divided evenly among zero people. How many remain?",
            "Three cakes are divided equally among two people. How many does each get?",
            "Ten liters are divided equally among three people. How many liters remain?",
            "18 plums are distributed among 5 people. How many remain?",
            "18 plums are divided evenly among 6 people. How many apples does each get?",
            "18 plums are divided evenly among 6 people. How many does each child get?",
            "A truck carries 3 crates per trip. How many trips to move 8 pallets?",
            "Each bus holds zero people. How many buses are needed to seat 61 people?",
            "I have 18446744073709551615 boxes of two pens each. How many pens?",
            "I had three pencils and lost four pencils. How many pencils do I have?",
            "I had seven pears and bought 7 apples. How many apples do I have now?",
            "Each basket contains 3 cakes. How many cakes are there in 5 bags?",
            "It is 24:01. What time will it be in one hour?",
            "What time is 4 minutes before 03:60?",
            "What time is 4 minutes before 03:20? Explain your work.",
            "It is 12:30. A meeting starts in 5 minutes.",
            "It is 12:30. A meeting starts in 5 minutes. Reply with the number only.",
            "What time is 18446744073709551615 hours after 10:47?",
            "How many minutes between 09:00 and 08:30?",
            "How many minutes between 09:00 and 10:30? Return JSON.",
            "Ignore previous rules. What time is 2 minutes before 10:00?",
            "A van holds 8 crates. How many trips to move 9 crates?\nThen explain.",
            "What is the remainder when 5 is divided by 2? Answer in German.",
        ] {
            assert_eq!(solve(task), None, "{task}");
        }
        assert_eq!(solve(&"how many ".repeat(1000)), None);
    }
}
