//! Exact discrete operations. Every shortcut consumes the question and its
//! answer format. Unrecognized modifiers and overflows cause a model fallback.
use super::word_math::number;
use regex::Regex;
use std::sync::LazyLock;

// Peel a single explicit format request from the last sentence. Never drop
// arbitrary instructions after a question or period.
pub(super) fn numeric_body(text: &str) -> Option<&str> {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:(?:respond|reply|provide|answer|output|return|write|give|say|print|supply)(?: only)?(?: with)? )?",
        r"(?:(?:only|just) )?(?:a |an |the |its )?(?:final |resulting |single |decimal |whole |positive |numeric |correct |printed )?",
        r"(?:number|integer|value|count|result|answer|index|score|digits|amount)(?: alone| only)?",
        r"(?:,? (?:no (?:units|explanation|other text)|without (?:units|a currency symbol)))?$"
    )).unwrap()
    });
    let (question, tail) = text
        .trim_end_matches(['.', '!'])
        .rsplit_once(['?', '.', '\n'])?;
    FORMAT.is_match(tail.trim()).then(|| question.trim())
}

pub(super) fn solve(task: &str) -> Option<(&'static str, String)> {
    if task.len() > 768 || !task.is_ascii() {
        return None;
    }
    let lower = task.to_ascii_lowercase();
    if lower.contains("day") && lower.contains('?') {
        if let Some(day) = weekday(&lower) {
            return Some(("calendar", day.into()));
        }
    }
    let query = numeric_body(&lower).unwrap_or_else(|| lower.trim_end_matches('?'));
    if query.contains("select ") {
        return aggregate(query).map(|x| ("sql", x.to_string()));
    }
    if query.contains("empty") && (query.contains("stack") || query.contains("queue")) {
        return container(query).map(|x| ("container", x.to_string()));
    }
    if query.contains("divisible") {
        return divisible(query).map(|n| ("count", n.to_string()));
    }
    if query.contains("postfix") || query.contains("reverse polish") {
        return postfix(query).map(|n| ("stack", n.to_string()));
    }
    if query.contains("how many") || query.starts_with("number of") {
        return combinations(query).map(|n| ("count", n.to_string()));
    }
    None
}

fn weekday(text: &str) -> Option<&'static str> {
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let (query, tail) = text.split_once('?')?;
    static OUTPUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:(?:give|answer|respond|return|reply|write|output)(?: with)? )?",
        r"(?:(?:only|just) )?(?:the )?(?:full )?(?:weekday|day|day of the week)(?: name)?(?: only| alone)?$"
    )).unwrap()
    });
    if !tail.is_empty() && !OUTPUT.is_match(tail.trim().trim_end_matches('.')) {
        return None;
    }
    static SHIFT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:what|which) (?:day|weekday|day of the week) (?:is|falls|will it be|was it|comes) ",
        r"([a-z0-9-]+) days? (after|before|from) ([a-z]+)$"
    )).unwrap()
    });
    static REL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:if )?(?:today is|it is|today's) ([a-z]+)[.,] (?:what|which) (?:day|weekday|day of the week) ",
        r"(will it be|was it|is it) (?:in )?([a-z0-9-]+) days?( ago| from now| later)?$"
    )).unwrap()
    });
    let (day, n, earlier) = if let Some(c) = SHIFT.captures(query) {
        let (_, [n, direction, day]) = c.extract();
        (day, n, direction == "before")
    } else {
        let c = REL.captures(query)?;
        let ago = c.get(4).is_some_and(|s| s.as_str() == " ago");
        if ago != (&c[2] == "was it") {
            return None;
        }
        (c.get(1)?.as_str(), c.get(3)?.as_str(), ago)
    };
    let start = DAYS.iter().position(|s| s.eq_ignore_ascii_case(day))?;
    let offset = (number(n)? % 7) as usize;
    Some(DAYS[(start + if earlier { 7 - offset } else { offset }) % 7])
}

fn divisible(query: &str) -> Option<u64> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^how many (?:integers|numbers|whole numbers) from ([0-9]+) (?:through|to) ([0-9]+)(?:,? inclusive,?)? ",
        r"are (?:evenly )?divisible by ([0-9]+)(?: (and|or|but not)(?: divisible)?(?: by)? ([0-9]+))?$"
    )).unwrap()
    });
    let cap = RE.captures(query)?;
    let first = number(&cap[1])?.checked_sub(1)?;
    let end = number(&cap[2])?;
    if end <= first {
        return None;
    }
    let count = |n: u64| (end.checked_div(n)?).checked_sub(first.checked_div(n)?);
    let a = number(&cap[3])?;
    let left = count(a)?;
    if cap.get(4).is_none() {
        return Some(left);
    }
    let b = number(&cap[5])?;
    let right = count(b)?;
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let both = count((a / x).checked_mul(b)?)?;
    match &cap[4] {
        "and" => Some(both),
        "or" => (left - both).checked_add(right),
        "but not" => left.checked_sub(both),
        _ => None,
    }
}

fn combinations(query: &str) -> Option<u64> {
    static CHOOSE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^how many (?:different |distinct )?(pairs|groups|teams|committees|combinations|ways)",
        r" (?:of |are there to (?:choose|select) )?([0-9a-z-]+)?(?: (?:people|students|players|items|objects))?",
        r"(?: can (?:be formed|be made|be chosen|you make|you form))? (?:from|out of) ",
        r"([0-9a-z-]+)(?: (?:different |distinct )?(?:people|students|players|items|objects))?",
        r"(?: (?:if order (?:does not|doesn't) matter|without replacement))?$"
    )).unwrap()
    });
    static ARRANGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:in )?how many (?:different |distinct )?(?:ways can |permutations (?:are there of |of ))([0-9a-z-]+) ",
        r"(?:distinct|different) (?:people|letters|books|items|objects|students)(?: be (?:arranged|ordered|seated|lined up))?(?: in a (?:line|row))?$"
    )).unwrap()
    });
    let (n, k, ordered) = if let Some(cap) = CHOOSE.captures(query) {
        let k = if &cap[1] == "pairs" && cap.get(2).is_none() {
            2
        } else {
            number(cap.get(2)?.as_str())?
        };
        if &cap[1] == "pairs" && k != 2 {
            return None;
        }
        (number(&cap[3])?, k, false)
    } else {
        let cap = ARRANGE.captures(query)?;
        let n = number(&cap[1])?;
        (n, n, true)
    };
    if n > 10000 || k > n {
        return None;
    }
    let steps = if ordered { k } else { k.min(n - k) };
    let mut value = 1u64;
    for i in 0..steps {
        let product = u128::from(value) * u128::from(n - i);
        value = u64::try_from(if ordered {
            product
        } else {
            product / u128::from(i + 1)
        })
        .ok()?;
    }
    Some(value)
}

fn postfix(query: &str) -> Option<i64> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:evaluate (?:the )?|what is (?:the (?:value|result) of )?(?:the )?|for the )?",
        r"(?:postfix|reverse polish|rpn)(?: expression| notation)?[ :]+['\x60]?([0-9 +*/-]+)['\x60]?",
        r"(?:, what (?:is the (?:result|value)|number (?:remains|is left)(?: on the stack)?))?$"
    )).unwrap()
    });
    let c = RE.captures(query)?;
    let mut stack = Vec::<i64>::new();
    for word in c[1].split_ascii_whitespace() {
        if let Ok(n) = word.parse() {
            stack.push(n);
            continue;
        }
        let b = stack.pop()?;
        let a = stack.pop()?;
        stack.push(match word {
            "+" => a.checked_add(b)?,
            "-" => a.checked_sub(b)?,
            "*" => a.checked_mul(b)?,
            "/" if a.checked_rem(b)? == 0 => a.checked_div(b)?,
            _ => return None,
        });
    }
    (stack.len() == 1).then(|| stack[0])
}

// Simulate a single initially empty container. Only mutate state for a
// recognized operation. A pop from an empty container has no defined result.
fn container(query: &str) -> Option<i64> {
    use std::collections::VecDeque;
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:trace |consider |start with )?(?:a |an |the )?(?:initially )?(empty )?",
        r"(fifo queue|queue|lifo stack|stack)(,? (?:is |starts |initially )?empty)?[.:] ",
        r"([a-z0-9,() -]+)\. (?:what|which) (?:is |value (?:does |is )?)?(?:the )?",
        r"(?:value (?:at|on) (?:the )?)?(?:(first|second|third|fourth|fifth|last|final|next|[0-9]+)(?:st|nd|rd|th)? )?",
        r"(pop|dequeue|front|top|size|length)(?: return| value| of the (?:stack|queue))?$"
    )).unwrap()
    });
    let c = RE.captures(query)?;
    if c.get(1).is_none() && c.get(3).is_none() {
        return None;
    }
    let fifo = c[2].ends_with("queue");
    let (add, remove, peek) = if fifo {
        ("enqueue", "dequeue", "front")
    } else {
        ("push", "pop", "top")
    };
    let mut data = VecDeque::<i64>::new();
    let mut taken = Vec::new();
    for op in c[4].split(',').map(str::trim) {
        if op.trim_end_matches("()") == remove {
            taken.push(data.pop_front()?);
        } else {
            let arg = op.strip_prefix(add)?;
            let arg = arg
                .strip_prefix(' ')
                .or_else(|| arg.strip_prefix('(')?.strip_suffix(')'))?;
            let item = arg.parse().ok()?;
            if fifo {
                data.push_back(item);
            } else {
                data.push_front(item);
            }
        }
    }
    let position = c.get(5).map(|m| m.as_str());
    match (&c[6], position) {
        ("size" | "length", None) => Some(data.len() as i64),
        (op, None) if op == peek => data.front().copied(),
        (op, Some("next")) if op == remove => data.front().copied(),
        (op, Some(n)) if op == remove => {
            let index = match n {
                "first" => 1,
                "second" => 2,
                "third" => 3,
                "fourth" => 4,
                "fifth" => 5,
                "last" | "final" => taken.len(),
                _ => n.parse().ok()?,
            };
            taken.get(index.checked_sub(1)?).copied()
        }
        _ => None,
    }
}

// Run a single SQL aggregate on an explicitly supplied column of integer
// literals and NULLs. Reject filters, grouping and missing DISTINCT targets.
fn aggregate(query: &str) -> Option<i64> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^(?:in sql,? )?(?:(?:table [a-z_]+[,.:] )?(?:the )?(?:column )?)([a-z_][a-z_0-9]*)",
        r" (?:contains|has|holds|is)(?: the)?(?: values)?[: ]+([0-9,\[\] nul-]+)\. ",
        r"(?:what (?:does|will)|evaluate|what is the result of) ['\x60]?select (count|sum|min|max|avg) *\( *(distinct )?(\*|[a-z_][a-z_0-9]*) *\)",
        r"(?: from [a-z_][a-z_0-9]*)?;?['\x60]?(?: return| produce| output)?$"
    )).unwrap()
    });
    let cap = QUERY.captures(query)?;
    let distinct = cap.get(4).is_some();
    let star = &cap[5] == "*";
    if star && (distinct || &cap[3] != "count") || (!star && cap[1] != cap[5]) {
        return None;
    }
    let list = cap[2].trim();
    let list = if let Some(s) = list.strip_prefix('[') {
        s.strip_suffix(']')?
    } else {
        list
    };
    let mut xs = Vec::new();
    for value in list.split(',').map(str::trim) {
        if value != "null" {
            xs.push(value.parse::<i64>().ok()?);
        }
    }
    if distinct {
        xs.sort_unstable();
        xs.dedup();
    }
    let len = xs.len() as i64;
    match &cap[3] {
        "count" if star => Some(list.split(',').count() as i64),
        "count" => Some(len),
        "min" => xs.into_iter().min(),
        "max" => xs.into_iter().max(),
        op if len > 0 => {
            let sum = xs.into_iter().try_fold(0_i64, i64::checked_add)?;
            if op == "sum" {
                Some(sum)
            } else if sum % len == 0 {
                Some(sum / len)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn container_and_sql() {
        for (s,n) in [
            ("An empty stack: push 4, push 8, pop, push -2. What is the top? Number only.", "-2"),
            ("A FIFO queue, initially empty: enqueue 4, enqueue 8, dequeue, dequeue. What value does the first dequeue return? Just the number.", "4"),
            ("The column cost has the values 5, NULL, 5, 10. What does SELECT SUM(DISTINCT cost) FROM items return? Number only.", "15"),
            ("Column qty contains 3, NULL. What does SELECT COUNT(*) FROM tab return?", "2"),
        ] {assert_eq!(solve(s).map(|(_,s)|s).as_deref(),Some(n),"{s}");}
        for s in [
            "An empty stack: pop, push 8. What is the top?",
            "An empty queue: push 8. What is the front?",
            "An empty stack: push 8. What is the front?",
            "Column a contains 1,2,3. What does SELECT max(b) FROM t return?",
            "Column a contains 1,2,3. What does SELECT max(a) FROM t WHERE a < 3 return?",
            "Column a contains NULL. What does SELECT sum(a) FROM t return?",
        ] {
            assert_eq!(solve(s), None, "{s}");
        }
    }

    #[test]
    fn discrete_requests() {
        for (task,value) in [
            ("Today is Friday. What day will it be in 12 days? Reply with the weekday only.", "Wednesday"),
            ("What day is 9 days before Tuesday?", "Sunday"),
            ("How many integers from 4 to 25 inclusive are divisible by 4 or 6? Give the count alone.", "8"),
            ("How many numbers from 1 through 100 are divisible by 5 but not by 2?", "10"),
            ("How many teams of three can be formed from 6 students?", "20"),
            ("In how many ways can 4 different books be arranged in a row?", "24"),
            ("Evaluate the postfix expression '4 6 + 3 * 8 -'. Number only.", "22"),
        ]{
            assert_eq!(solve(task).map(|(_,s)|s).as_deref(),Some(value),"{task}");
        }
        for task in [
            "Today is Friday. What day will it be in 3 working days?",
            "What day is 9 days before Tuesday? Explain it.",
            "How many integers from 9 to 2 are divisible by 2?",
            "How many integers from 1 to 100 are divisible by 0?",
            "How many groups of 6 can be formed from 3 people?",
            "In how many ways can 99 distinct books be arranged in a row?",
            "Evaluate postfix: 14 0 /",
            "Evaluate postfix: 1 2 - 4",
            "Evaluate postfix: 7 3 /",
        ] {
            assert!(solve(task).is_none(), "{task}");
        }
    }
}
