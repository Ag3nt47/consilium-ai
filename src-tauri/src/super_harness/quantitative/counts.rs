//! Conservation equations, intersections, bounded integer feasibility,
//! and combinations of two named populations.
use super::*;
use Answer::{Ratio, Whole};

pub(super) fn solve(facts: &[&str], ask: &str) -> Option<Answer> {
    let first = facts.first()?;
    let has = |word: &str| facts.iter().any(|s| s.contains(word));
    if has("ratio ") {
        return balanced(facts, ask);
    }
    if first.starts_with("between ") || first.starts_with("from ") {
        return residues(facts, ask);
    }
    if first.contains("average") || first.contains("mean") {
        return corrected_mean(facts, ask);
    }
    if has("at least one of three ") || has("at least one of 3 ") {
        return overlap(facts, ask);
    }
    if has("sheet") {
        return print_capacity(facts, ask);
    }
    if ask.starts_with("how many") && facts.len() >= 2 {
        return selections(facts, ask);
    }
    None
}

// Solve two independent changes to counts proportional to a:b, allowing
// non-coprime input ratios and either order for the updates.
fn balanced(facts: &[&str], ask: &str) -> Option<Answer> {
    let [relation, changes] = bind(facts, [&["ratio "], &[]])?;
    let [container, a, b, x, y] = parse!(
        relation,
        r"(?:a |an |the )?([a-z]+) (?:has|holds|contains|stores) ([a-z]+) and ([a-z]+) ",
        r"in (?:the |a )?ratio (?:of )?([a-z0-9-]+)(?: to |:) *([a-z0-9-]+)"
    )?;
    if same(a, b) {
        return None;
    }
    let [u, v] = parse!(
        changes,
        r"(?:after|when) (.+?) and (.+?),? (?:there are (?:equally many of each|equal numbers of each)|the (?:two )?(?:amounts|counts|numbers) are equal)"
    )?;
    fn shift(clause: &str) -> Option<(&str, i128)> {
        let [n, label, action] = parse!(
            clause,
            r"([a-z0-9-]+) ([a-z]+) (?:are |is |were |was )?(added|removed|taken away|lost|sold|bought)"
        )?;
        let n = uint(n)?;
        Some((
            label,
            if matches!(action, "added" | "bought") {
                n
            } else {
                -n
            },
        ))
    }
    let ((l, du), (r, dv)) = (shift(u)?, shift(v)?);
    let (da, db) = if same(l, a) && same(r, b) {
        (du, dv)
    } else if same(l, b) && same(r, a) {
        (dv, du)
    } else {
        return None;
    };
    let (x, y) = (positive(x)?, positive(y)?);
    let na = exact_div((db - da) * x, x - y)?;
    let nb = exact_div((db - da) * y, x - y)?;
    if na <= 0 || nb <= 0 || na + da < 0 {
        return None;
    }
    let [label, place] = parse!(
        ask,
        r"how many ([a-z]+) (?:were|was)(?: there)?((?: in (?:the )?[a-z]+)?) (?:originally|initially|at first)"
    )?;
    if !place.is_empty() && place.split_whitespace().last() != Some(container) {
        return None;
    }
    if same(label, a) {
        Some(Whole(na))
    } else if same(label, b) {
        Some(Whole(nb))
    } else if matches!(
        label,
        "items" | "objects" | "things" | "entries" | "pieces" | "records" | "people"
    ) {
        Some(Whole(na + nb))
    } else {
        None
    }
}

// Only an answer unique over the requested range qualifies. Iterate a single
// arithmetic progression, rather than trying each integer for each condition.
fn residues(facts: &[&str], ask: &str) -> Option<Answer> {
    let (range, rules) = facts.split_first()?;
    if !(2..=6).contains(&rules.len()) {
        return None;
    }
    let [lo, hi, noun, action] = parse!(
        range,
        r"(?:between|from) ([a-z0-9-]+) (?:and|to|through) ([a-z0-9-]+) ([a-z]+) ([a-z]+(?: [a-z]+)?)"
    )?;
    let [wanted, query] = parse!(ask, r"how many ([a-z]+) ([a-z]+(?: [a-z]+)?)")?;
    if !same(noun, wanted) || action != query {
        return None;
    }
    let (lo, hi) = (uint(lo)?, uint(hi)?);
    if hi < lo {
        return None;
    }
    let mut conditions = vec![];
    for rule in rules {
        let [size, remainder, unit] = parse!(
            rule,
            r"(?:making|forming|creating|arranging) (?:as many )?(?:groups|teams|rows|packs) of ([a-z0-9-]+)",
            r"(?: as possible)?(?: instead)? leaves ([a-z0-9-]+)((?: [a-z]+)?) (?:over|left|left over|remaining)"
        )?;
        if !unit.is_empty() && !same(noun, unit.trim()) {
            return None;
        }
        let (m, r) = (positive(size)?, uint(remainder)?);
        if r >= m {
            return None;
        }
        conditions.push((m, r));
    }
    let &(step, residue) = conditions.iter().max()?;
    let mut candidate = lo + (residue - lo).rem_euclid(step);
    let mut found = None;
    while candidate <= hi {
        if conditions.iter().all(|&(m, r)| candidate % m == r) && found.replace(candidate).is_some()
        {
            return None;
        }
        candidate += step;
    }
    let unique = found?;
    // "Between" can be inclusive or exclusive.
    if range.starts_with("between ") && (unique == lo || unique == hi) {
        return None;
    }
    Some(Whole(unique))
}

fn corrected_mean(facts: &[&str], ask: &str) -> Option<Answer> {
    let (summary, adjustments) = facts.split_first()?;
    let [count, subject, average, unit] = parse!(
        summary,
        r"([a-z0-9-]+) ([a-z]+(?: [a-z]+)?) (?:averaged|had (?:a mean|an average) of) ([0-9.]+) ([a-z]+)"
    )?;
    let mut count = positive(count)?;
    let mut total = count * fixed(average)?;
    let mut corrected = false;
    for clause in adjustments {
        if let Some([old, u, new, v]) = parse!(
            clause,
            r"(?:one|a (?:reading|value|entry)) was (?:recorded|entered|reported) as ([0-9.]+) ([a-z]+) ",
            r"(?:when it should have been|instead of|but should have been) ([0-9.]+)((?: [a-z]+)?)"
        ) {
            let old = fixed(old)?;
            if corrected || old > total || !same(u, unit) || !v.is_empty() && !same(v.trim(), unit)
            {
                return None;
            }
            total = total - old + fixed(new)?;
            corrected = true;
        } else {
            let [ordinal, category, value, u] = parse!(
                clause,
                r"(?:a |an |the )?([a-z]+) ([a-z]+) (?:was|took|measured|lasted) ([0-9.]+) ([a-z]+)"
            )?;
            let first = subject.split_whitespace().next()?;
            if !same(u, unit) || !same(category, first) {
                return None;
            }
            const ORDINALS: [&str; 13] = [
                "", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
                "ninth", "tenth", "eleventh", "twelfth",
            ];
            count += 1;
            if !matches!(ordinal, "new" | "extra" | "additional")
                && ORDINALS.get(count as usize) != Some(&ordinal)
            {
                return None;
            }
            total += fixed(value)?;
        }
    }
    let [u, tail] = parse!(
        ask,
        r"(?:what is|find|calculate) the (?:corrected|updated|new) (?:mean|average)(?: time| duration| value)? in ([a-z]+)",
        r"((?: (?:across|over|for) all [a-z0-9-]+ [a-z]+)?)"
    )?;
    if !corrected || !same(unit, u) {
        return None;
    }
    if !tail.is_empty() {
        let mut tokens = tail.split_ascii_whitespace().rev();
        let collection = tokens.next()?;
        let confirmed = uint(tokens.next()?)?;
        let base = subject.split_whitespace().next()?;
        if confirmed != count || !same(base, collection) {
            return None;
        }
    }
    Some(Ratio(total, count * SCALE))
}

fn overlap(facts: &[&str], ask: &str) -> Option<Answer> {
    let [population, counts, intersection] = bind(facts, [&["at least one"], &[], &[" all "]])?;
    let [n, people, verb, groups] = parse!(
        population,
        r"(?:(?:at|in|during) (?:a |an |the )?[a-z]+, )?([a-z0-9-]+) ([a-z]+) ",
        r"(attended|took|joined|visited|entered|completed|signed up for) at least one of (?:three|3) ([a-z]+)"
    )?;
    let [names, a, b, c] = parse!(
        counts,
        r"(?:attendance|enrollment|participation|counts?) (?:at|in|for) (?:the )?([a-z]+) (?:was|were|is|are) ",
        r"([a-z0-9-]+), ([a-z0-9-]+),? and ([a-z0-9-]+)(?: respectively)?"
    )?;
    let [triple, who, act] = parse!(
        intersection,
        r"([a-z0-9-]+) ([a-z]+) ([a-z ]+) all (?:three|3)"
    )?;
    let [subject, q, howmany, group] = parse!(
        ask,
        r"how many ((?:[a-z]+ )?)(attended|took|joined|visited|entered|completed|signed up for) exactly ([a-z0-9-]+) ([a-z]+)"
    )?;
    if !same(names, groups)
        || !same(groups, group)
        || !same(who, people)
        || act != verb
        || q != verb
        || !subject.is_empty() && !same(subject.trim(), people)
    {
        return None;
    }
    let (n, t) = (uint(n)?, uint(triple)?);
    let sizes = [uint(a)?, uint(b)?, uint(c)?];
    if sizes.iter().any(|&x| x < t || x > n) {
        return None;
    }
    let both = sizes.iter().sum::<i128>() - n - 2 * t;
    let single = n - both - t;
    if both < 0 || single < 0 {
        return None;
    }
    Some(Whole(match uint(howmany)? {
        1 => single,
        2 => both,
        3 => t,
        _ => return None,
    }))
}

fn choose(n: i128, k: i128) -> i128 {
    if k < 0 || k > n || n < 0 {
        return 0;
    }
    (1..=k.min(n - k)).fold(1, |v, i| v * (n - i + 1) / i)
}

// Counts unordered choices from two disjoint pools. A forbidden pair can
// occur within a pool or span both. Condition on the number from the first.
fn selections(facts: &[&str], ask: &str) -> Option<Answer> {
    let [selection, bounds, ban] = bind(facts, [&[], &["at least "], &[" together"]])?;
    let [size, group, n, a, m, b] = parse!(
        selection,
        r"(?:(?:we|i) (?:need|want|choose|select|form)|choose|select|form) (?:a |an )?([a-z0-9-]+)[- ](?:person|member) ",
        r"([a-z]+) (?:from|out of) ([a-z0-9-]+) ([a-z]+) and ([a-z0-9-]+) ([a-z]+)"
    )?;
    let [which, minimum] = parse!(
        bounds,
        r"(it|the [a-z]+) must (?:include|contain|have) at least ([a-z0-9-]+) (?:of|from) each [a-z]+"
    )?;
    if which != "it" && which.strip_prefix("the ") != Some(group) {
        return None;
    }
    let [group_query] = parse!(
        ask,
        r"how many (?:different |distinct |such )?([a-z]+) (?:are possible|can (?:we|i) (?:choose|form)|can be formed)"
    )?;
    if same(a, b) || !same(group, group_query) {
        return None;
    }
    let (n, m, k, min) = (
        positive(n)?,
        positive(m)?,
        positive(size)?,
        positive(minimum)?,
    );
    if n + m > 60 || k > n + m {
        return None;
    }
    let (left, right) = if let Some([kind]) = parse!(
        ban,
        r"(?:two|2) (?:particular|specific|named) ([a-z]+) cannot (?:serve|be chosen|sit|work|be selected) together"
    ) {
        if same(a, kind) {
            (2, 0)
        } else if same(b, kind) {
            (0, 2)
        } else {
            return None;
        }
    } else {
        let [x, y] = parse!(
            ban,
            r"(?:one|a) particular ([a-z]+) and (?:one|a) particular ([a-z]+) cannot (?:serve|be chosen|sit|work|be selected) together"
        )?;
        if !(same(a, x) && same(b, y) || same(a, y) && same(b, x)) {
            return None;
        }
        (1, 1)
    };
    if n < left || m < right {
        return None;
    }
    let count = (min..=k - min)
        .map(|i| {
            choose(n, i) * choose(m, k - i)
                - choose(n - left, i - left) * choose(m - right, k - i - right)
        })
        .sum();
    Some(Whole(count))
}

fn print_capacity(facts: &[&str], ask: &str) -> Option<Answer> {
    let [budget, document, groups] = bind(facts, [&[" sheets"], &["-page "], &[" its own "]])?;
    let [sheets] = parse!(
        budget,
        r"(?:i have|we have|there are) ([a-z0-9-]+) sheets(?: of paper)?"
    )?;
    let [pages, kind, sides, cover] = parse!(
        document,
        r"each ([a-z0-9-]+)-page ([a-z]+) is printed (double-sided|single-sided|duplex)",
        r"((?:,? (?:plus|with) a separate (?:cover|title) sheet)?)"
    )?;
    let [size, label] = parse!(
        groups,
        r"(?:we|i) (?:also )?need an? [a-z]+ on its own sheet (?:for|per) each (?:group|batch|set) of ([a-z0-9-]+) ([a-z]+)",
        r",? including (?:any |the )?(?:final |last )?(?:partial|incomplete) (?:group|batch|set)"
    )?;
    let [query] = parse!(
        ask,
        r"what is the (?:maximum|largest) number of (?:complete )?([a-z]+) (?:i|we) can print"
    )?;
    if !same(kind, label) || !same(kind, query) {
        return None;
    }
    let per = ceiling(
        positive(pages)?,
        if sides == "single-sided" { 1 } else { 2 },
    )? + i128::from(!cover.is_empty());
    let (budget, batch) = (uint(sheets)?, positive(size)?);
    let (mut lo, mut hi) = (0, budget / per + 1);
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if per * mid + ceiling(mid, batch)? <= budget {
            lo = mid
        } else {
            hi = mid
        }
    }
    Some(Whole(lo))
}
