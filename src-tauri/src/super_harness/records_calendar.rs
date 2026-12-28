//! Gregorian dates, local clock offsets and dated records. Dates without a
//! year are only compared within a shared year and never accept leap day.
use super::intervals::clock;
use super::{cents, count, identifier, ordinal, price, sentences, BTreeMap, BTreeSet};

fn position(names: &[&str], token: &str) -> Option<usize> {
    names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(token) || name[..3].eq_ignore_ascii_case(token))
}
pub(super) fn weekday(s: &str) -> Option<usize> {
    position(
        &[
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ],
        s,
    )
}
pub(super) fn month(s: &str) -> Option<usize> {
    position(
        &[
            "january",
            "february",
            "march",
            "april",
            "may",
            "june",
            "july",
            "august",
            "september",
            "october",
            "november",
            "december",
        ],
        s,
    )
    .map(|n| n + 1)
}

#[derive(Clone, Copy, Debug)]
struct Date {
    y: i32,
    m: usize,
    d: u32,
}
impl Date {
    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
    fn serial(self) -> Option<i32> {
        ordinal(&self.iso())
    }
    fn new(y: i32, m: usize, d: u32) -> Option<Self> {
        let day = Self { y, m, d };
        day.serial()?;
        Some(day)
    }
    fn read(s: &str, year: Option<i32>) -> Option<Self> {
        if s.contains('-') {
            ordinal(s)?;
            return Some(Self {
                y: s[..4].parse().ok()?,
                m: s[5..7].parse().ok()?,
                d: s[8..].parse().ok()?,
            });
        }
        let clean = s.replace(',', "");
        let mut parts = clean.split_ascii_whitespace();
        let (a, b) = (parts.next()?, parts.next()?);
        let y = match parts.next() {
            Some(y) if y.len() == 4 => y.parse().ok()?,
            None => year?,
            _ => return None,
        };
        if parts.next().is_some() {
            return None;
        }
        let (m, d) = if let Some(m) = month(a) {
            (m, b)
        } else {
            (month(b)?, a)
        };
        Self::new(y, m, d.parse().ok()?)
    }
    fn tomorrow(self) -> Option<Self> {
        Self::new(self.y, self.m, self.d + 1)
            .or_else(|| Self::new(self.y, self.m + 1, 1))
            .or_else(|| Self::new(self.y + 1, 1, 1))
    }
    fn day(self) -> Option<usize> {
        Some((self.serial()? as usize - 1) % 7)
    }
}

fn sequence(s: &str) -> Option<u32> {
    let ordinals = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "eleventh", "twelfth",
    ];
    if let Some(n) = ordinals.iter().position(|v| s.eq_ignore_ascii_case(v)) {
        return Some((n + 1) as u32);
    }
    if let Some(n) = count(s) {
        return (1..=366).contains(&n).then_some(n);
    }
    let digits = s.find(|c: char| !c.is_ascii_digit())?;
    let n = count(&s[..digits])?;
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    ((1..=366).contains(&n) && s[digits..].eq_ignore_ascii_case(suffix)).then_some(n)
}

struct Calendar {
    start: usize,
    end: usize,
    closed: BTreeSet<i32>,
}
impl Calendar {
    fn open(&self, d: Date) -> Option<bool> {
        let weekday = d.day()?;
        let active = if self.start <= self.end {
            (self.start..=self.end).contains(&weekday)
        } else {
            weekday >= self.start || weekday <= self.end
        };
        Some(active && !self.closed.contains(&d.serial()?))
    }
    fn advance(&self, mut d: Date, mut n: u32) -> Option<Date> {
        // A calendar can be as sparse as one opening per week. Limit any
        // supplied day count so a query cannot turn into an unbounded walk.
        for _ in 0..4096 {
            if n == 0 {
                return Some(d);
            }
            d = d.tomorrow()?;
            if self.open(d)? {
                n -= 1;
            }
        }
        None
    }
}
pub(super) fn business(head: &str) -> Option<String> {
    let parts = sentences(head);
    let [filing, cutoff, rule, week, output] = parts.as_slice() else {
        return None;
    };
    if !grammar!(
        r"(?:give|return|reply|output|provide)(?: with)? (?:only |just )?(?:(?:the )?(?:due ",
        r")?date (?:in |as )?)?yyyy-mm-dd(?: format)?(?: only)?"
    )
    .is_match(output)
    {
        return None;
    }
    let a = grammar!(
        r"(?:i |we )?(?:submitted|filed|sent|received)(?: (?:my |our |a |an |the )?[a-z-]+)? ",
        r"at (\d\d?:\d\d) on (?:([a-z]+), )?([a-z0-9, -]+)"
    )
    .captures(filing)?;
    let mut day = Date::read(&a[3], None)?;
    if let Some(w) = a.get(2) {
        if weekday(w.as_str())? != day.day()? {
            return None;
        }
    }
    let b = grammar!(
        r"(?:submissions|applications|filings|requests|forms|orders)(?: received| submitted)? ",
        r"(after|at or after) (\d\d?:\d\d) (?:are )?(?:logged|recorded|processed) (?:on ",
        r")?(?:the )?next business day"
    )
    .captures(cutoff)?;
    let c = grammar!(
        r"(?:(?:a |the |our )?[a-z-]+ is |[a-z-]+ )?due (?:on )?(?:the )?([a-z0-9]+) business ",
        r"days? after (?:the )?(?:log date|logging|recording|logged date|processing date)"
    )
    .captures(rule)?;
    let w = grammar!(
        r"(?:business days|working days) (?:are )?([a-z]+)(?: through | to |-| until )([a-z]+)",
        r"(?:,? (?:except (?:the [a-z]+ is closed )?|excluding |closed (?:on )?)([a-z0-9, -]+))?"
    )
    .captures(week)?;
    let mut calendar = Calendar {
        start: weekday(&w[1])?,
        end: weekday(&w[2])?,
        closed: BTreeSet::new(),
    };
    if let Some(days) = w.get(3) {
        for day_text in days.as_str().split(" and ").flat_map(|t| t.split(", ")) {
            let d = Date::read(day_text, Some(day.y))?;
            if !day_text.contains('-') && d.serial()? < day.serial()? {
                return None;
            }
            calendar.closed.insert(d.serial()?);
        }
    }
    let time = clock(&a[1])?;
    let limit = clock(&b[2])?;
    if time > limit
        || (time == limit && b[1].eq_ignore_ascii_case("at or after"))
        || !calendar.open(day)?
    {
        day = calendar.advance(day, 1)?;
    }
    Some(calendar.advance(day, sequence(&c[1])?)?.iso())
}

pub(super) fn stay(head: &str) -> Option<String> {
    let clauses = sentences(head);
    let [arrival, first, later, question, extra @ .., format] = clauses.as_slice() else {
        return None;
    };
    if !grammar!(
        r"(?:what|which) (?:is the |are the )?check[ -]?out date and (?:total |room ",
        r")?(?:cost|charge|price)(?: should i (?:put|write|list) on (?:the |my )?[a-z ",
        r"]+)?|(?:compute|find|calculate) (?:the )?check[ -]?out date and (?:total |room ",
        r")?(?:cost|charge|price)"
    )
    .is_match(question)
        || !grammar!(
            r"(?:return|reply|output|give)(?: only| just)? (?:with |in )?(?:the )?(?:format ",
            r")?yyyy-mm-dd \$(?:[0-9]+|amount|total)(?: only)?"
        )
        .is_match(format)
    {
        return None;
    }
    let a = grammar!(
        r"(?:(?:my|our|a|the) )?(?:(?:[a-z]+ )?(?:stay|reservation|booking) ",
        r"(?:begins|starts)|(?:i |we )?check[ -]?in) (?:on )?(\d{4}-\d\d-\d\d) (?:and lasts ",
        r"|for )([a-z0-9-]+) nights?"
    )
    .captures(arrival)?;
    let mut date = Date::read(&a[1], None)?;
    let nights = count(&a[2])?;
    if !(1..=3660).contains(&nights) {
        return None;
    }
    for info in extra {
        if grammar!(r"(?:ignore|exclude|no) (?:tax|taxes)(?: and fees)?").is_match(info) {
            continue;
        }
        let leap = grammar!(r"(\d{4}) is a leap year").captures(info)?;
        let year = leap[1].parse().ok()?;
        if year != date.y {
            return None;
        }
        Date::new(year, 2, 29)?;
    }
    let b = grammar!(
        r"(?:the )?first ([a-z0-9-]+) nights? (?:costs?|are|at) (\$[0-9.]+)(?: each| per night)?"
    )
    .captures(first)?;
    let c = grammar!(
        r"(?:each |the )?(?:remaining|later|subsequent|additional|other) nights? ",
        r"(?:costs?|are|at) (\$[0-9.]+)(?: each| per night)?"
    )
    .captures(later)?;
    let tier = count(&b[1])?.min(nights);
    let low = cents(&b[2])?.checked_mul(tier.into())?;
    let high = cents(&c[1])?.checked_mul((nights - tier).into())?;
    for _ in 0..nights {
        date = date.tomorrow()?;
    }
    Some(format!("{} {}", date.iso(), price(low.checked_add(high)?)))
}

fn utc_offset(s: &str) -> Option<i32> {
    if s.is_empty() {
        return Some(0);
    }
    let sign = match s.as_bytes().first()? {
        b'-' => -1,
        b'+' => 1,
        _ => return None,
    };
    let (h, m) = s[1..].split_once(':').unwrap_or((&s[1..], "00"));
    let hours = h.parse::<i32>().ok()?;
    let mins = m.parse::<i32>().ok()?;
    (mins < 60 && (hours < 14 || (hours == 14 && mins == 0))).then_some(sign * (60 * hours + mins))
}

pub(super) fn order_events(head: &str, data: &str) -> Option<String> {
    let parts = sentences(head);
    let [context @ .., spec] = parts.as_slice() else {
        return None;
    };
    let sep = grammar!(
        r"(?:reply|give|return|list|output)(?: with)? (?:just |only )?(?:the ",
        r")?(?:ids|codes|labels) separated by (commas|spaces)(?:,? (no spaces|with spaces))?"
    )
    .captures(spec)?;
    let delimiter = if sep[1].eq_ignore_ascii_case("spaces") {
        if sep.get(2).is_some() {
            return None;
        }
        " "
    } else if sep
        .get(2)
        .is_some_and(|s| s.as_str().eq_ignore_ascii_case("with spaces"))
    {
        ", "
    } else {
        ","
    };
    let mut reverse = None;
    for line in context {
        if grammar!(r"(?:these |the )?[a-z -]+ (?:use|are in) local time").is_match(line) {
            continue;
        }
        if let Some(c) = grammar!(r"utc([+-]\d\d?) means ([a-z0-9]+) hours? (ahead of|behind) utc")
            .captures(line)
        {
            let diff = utc_offset(&c[1])?;
            if diff.abs() / 60 != i32::try_from(count(&c[2])?).ok()?
                || (diff > 0) != c[3].eq_ignore_ascii_case("ahead of")
            {
                return None;
            }
            continue;
        }
        let c = grammar!(
            r"(?:put|sort|order|list|rank) (?:the )?(?:[a-z-]+ )?(?:codes|ids|labels|events)(?: ",
            r"in order)? (?:from )?(earliest to latest|latest to earliest)(?: by (?:actual ",
            r"instant|utc|absolute time))?"
        )
        .captures(line)?;
        if reverse
            .replace(c[1].eq_ignore_ascii_case("latest to earliest"))
            .is_some()
        {
            return None;
        }
    }
    let mut times = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut explicit = None;
    for line in data.lines() {
        let row = grammar!(
            r"([a-z0-9_-]+)\s+([0-9]{4}-\d\d-\d\d|\d\d? [a-z]+|[a-z]+ ",
            r"\d\d?)\s+(\d\d?:\d\d)\s+utc([+-]\d\d?(?::\d\d)?)?"
        )
        .captures(line.trim())?;
        let year = row[2].contains('-');
        if explicit
            .replace(year)
            .is_some_and(|previous| year != previous)
        {
            return None;
        }
        let instant = i64::from(Date::read(&row[2], Some(2001))?.serial()?) * 1440
            + clock(&row[3])? as i64
            - i64::from(utc_offset(row.get(4).map_or("", |s| s.as_str()))?);
        if times.insert(instant, row[1].to_owned()).is_some()
            || !seen.insert(row[1].to_ascii_lowercase())
        {
            return None;
        }
    }
    let mut ids = times.into_values().collect::<Vec<_>>();
    if reverse? {
        ids.reverse();
    }
    Some(ids.join(delimiter))
}

pub(super) fn latest(head: &str, data: &str) -> Option<String> {
    let parts = sentences(head);
    let [context @ .., rule, format] = parts.as_slice() else {
        return None;
    };
    if context.len() > 1
        || context.first().is_some_and(|s| {
            !grammar!(
                r"(?:please )?(?:build|rebuild|update|prepare|create) (?:the |our )?(?:[a-z-]+ ",
                r")?(?:roster|list|guest list)"
            )
            .is_match(s)
        })
        || !grammar!(
            r"each (?:person|guest|attendee)'s latest (?:dated )?(?:message|reply|response) ",
            r"(?:replaces|overrides) (?:their |the )?(?:earlier|prior|previous) ",
            r"(?:response|reply|message)|(?:use|keep|take) (?:only )?the latest (?:dated ",
            r")?(?:response|reply|message) (?:for|per) (?:each )?(?:guest|name|person)"
        )
        .is_match(rule)
    {
        return None;
    }
    let spec = grammar!(
        r"(?:give|list|return|output)(?: just| only)? (?:the ",
        r")?(confirmed|declined|pending)(?: attendees'| guests')? (?:first )?names in ",
        r"alphabetical order as a json array(?: only)?"
    )
    .captures(format)?;
    let mut latest = BTreeMap::<String, (i32, String, String)>::new();
    let mut explicit = None;
    let mut history = BTreeMap::new();
    for row in data.lines() {
        let c = grammar!(
            r"([0-9]{4}-\d\d-\d\d|\d\d? [a-z]+|[a-z]+ \d\d?):\s*([a-z'-]+) ",
            r"(confirmed|declined|pending)\.?"
        )
        .captures(row.trim())?;
        let year = c[1].contains('-');
        if explicit.replace(year).is_some_and(|y| y != year) {
            return None;
        }
        let date = Date::read(&c[1], Some(2001))?.serial()?;
        let name = c[2].to_ascii_lowercase();
        if !identifier(&name) {
            return None;
        }
        let state = c[3].to_ascii_lowercase();
        if history
            .insert((name.clone(), date), state.clone())
            .is_some_and(|s| s != state)
        {
            return None;
        }
        if latest.get(&name).is_none_or(|r| r.0 < date) {
            latest.insert(name, (date, c[2].to_owned(), state));
        }
    }
    let names = latest
        .into_values()
        .filter(|(_, _, state)| state.eq_ignore_ascii_case(&spec[1]))
        .map(|(_, name, _)| name)
        .collect::<Vec<_>>();
    serde_json::to_string(&names).ok()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{check, decline};
    #[test]
    fn billing_tiers_cross_calendar_boundaries() {
        check("Our stay starts on 2024-02-27 and lasts 3 nights. First 1 night costs $12.50. Remaining nights cost $8.25 each. Find checkout date and total cost. Return only YYYY-MM-DD $amount.","2024-03-01 $29");
        check("A reservation begins 2099-12-31 for two nights. First 3 nights cost $90 each. Each additional night costs $50. Calculate checkout date and room charge. Give just YYYY-MM-DD $amount.","2100-01-02 $180");
        decline("My stay starts 2100-02-29 for 5 nights. First 3 nights cost $30. Remaining nights cost $10. Find checkout date and total cost. Return YYYY-MM-DD $total.");
    }
    #[test]
    fn business_deadlines_and_closures() {
        let task="Filed a request at 13:30 on 2026-12-24. Forms after 13:30 are logged the next business day. Due 2 business days after logging. Working days Monday to Friday, excluding December 25. Return YYYY-MM-DD.";
        check(task, "2026-12-29");
        check(
            &task.replace("after 13:30", "at or after 13:30"),
            "2026-12-30",
        );
        decline(&task.replace("2026-12-24", "Monday, December 24, 2026"));
        decline(&task.replace("2 business", "2foo business"));
        check(&task.replace("2 business", "2nd business"), "2026-12-29");
    }
    #[test]
    fn sort_instants_and_reduce_history() {
        let task="Sort codes latest to earliest by UTC. Give the IDs separated by commas, no spaces.\nB 2026-05-03 00:35 UTC+05:30\nA 2026-05-02 19:30 UTC\nC 2026-05-02 15:01 UTC-4";
        check(task, "A,B,C");
        decline(&task.replace("19:30", "19:05"));
        let history="Keep the latest response per name. List confirmed names in alphabetical order as a JSON array.\nJuly 6: Kay declined\nJuly 3: Kay confirmed\nJuly 2: Bea confirmed";
        check(history, r#"["Bea"]"#);
        decline(&history.replace("July 6", "July 3"));
    }
}
