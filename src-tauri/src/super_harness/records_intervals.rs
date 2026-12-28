//! Daily schedules at minute resolution. A minute belongs to [start,end).
//! Intersect availability, union outages and subtract booked intervals.
use super::{count, identifier, number_only, sentences, Cheapest, Sheet};
use std::collections::BTreeSet;

const DAY: usize = 24 * 60;
type Minutes = [bool; DAY];
pub(super) fn clock(s: &str) -> Option<usize> {
    if s.eq_ignore_ascii_case("noon") {
        return Some(12 * 60);
    }
    if s.eq_ignore_ascii_case("midnight") {
        return Some(0);
    }
    let (h, m) = s.split_once(':')?;
    if !(1..=2).contains(&h.len()) || m.len() != 2 {
        return None;
    }
    let (h, m) = (h.parse::<usize>().ok()?, m.parse::<usize>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}
fn display(minute: usize) -> Option<String> {
    (minute < DAY).then(|| format!("{:02}:{:02}", minute / 60, minute % 60))
}

fn span(text: &str) -> Option<std::ops::Range<usize>> {
    let s = text.trim().to_ascii_lowercase();
    let (a, b) = s.split_once(" to ").or_else(|| s.split_once('-'))?;
    let (start, end) = (clock(a.trim())?, clock(b.trim())?);
    (start < end).then_some(start..end)
}

fn ranges(text: &str) -> Option<Vec<std::ops::Range<usize>>> {
    text.to_ascii_lowercase()
        .replace(", and ", ",")
        .replace(" and ", ",")
        .split(',')
        .map(span)
        .collect()
}

pub(super) fn downtime(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [instructions @ .., output] = clauses.as_slice() else {
        return None;
    };
    if !number_only(output) {
        return None;
    }
    let mut window = None;
    let mut union = false;
    let mut total = false;
    for phrase in instructions {
        if grammar!(
            r"(?:the )?[a-z ']+ (?:whenever|when|if) (?:either|any) (?:[a-z-]+ ",
            r"){0,3}(?:was|is|goes) down"
        )
        .is_match(phrase)
        {
            union = true;
            continue;
        }
        if let Some(spec) = grammar!(
            r"(?:count|consider|include) only (?:the )?(?:time )?(?:during ",
            r")?(?:opening|business|working) hours(?:,|:| from)? ([\x20-\x7e]+)"
        )
        .captures(phrase)
        {
            if window.replace(span(&spec[1])?).is_some() {
                return None;
            }
            continue;
        }
        if grammar!(r"how many minutes (?:today )?were [a-z -]+ unavailable (?:in )?total")
            .is_match(phrase)
        {
            total = true;
            continue;
        }
        let req = grammar!(
            r"(?:compute|count|find|give|calculate) (?:the )?(?:total )?(?:combined |union of ",
            r")?(?:downtime|outage minutes|outages)(?: in minutes)? (?:during|within|from) ",
            r"([\x20-\x7e]+)"
        )
        .captures(phrase)?;
        if window.replace(span(&req[1])?).is_some() {
            return None;
        }
        union = true;
        total = true;
    }
    if !union || !total {
        return None;
    }
    let mut minutes = [false; DAY];
    for row in data.lines() {
        let row =
            grammar!(r"[a-z0-9 _-]+ (?:outages?|downtime|interruptions?|offline): ([\x20-\x7e]+)")
                .captures(row.trim())?;
        for r in ranges(&row[1])? {
            minutes[r].fill(true);
        }
    }
    Some(minutes[window?].iter().filter(|v| **v).count().to_string())
}

pub(super) fn free_slot(head: &str) -> Option<String> {
    let clauses = sentences(head);
    let [request, calendar @ .., output] = clauses.as_slice() else {
        return None;
    };
    let q = grammar!(
        r"(?:find|choose|schedule|book|what is) (?:our |the )?earliest ([a-z0-9]+)[ ",
        r"-]minutes? (?:[a-z-]+ )?(?:slot|window|appointment|meeting)(?: today)?"
    )
    .captures(request)?;
    let n = count(&q[1])? as usize;
    if n == 0
        || n >= DAY
        || !grammar!(
            r"(?:give|return|reply|output)(?: just| only)? (?:the )?(?:start and end as |in |with ",
            r")?hh:mm-hh:mm(?: only)?"
        )
        .is_match(output)
    {
        return None;
    }
    let mut common: Minutes = [true; DAY];
    let mut booked = Vec::new();
    let mut pad = None;
    let mut entities = BTreeSet::new();
    for clause in calendar {
        if let Some(buffer) = grammar!(
            r"(?:allow|leave|reserve|add) ([a-z0-9]+) minutes?(?: of (?:empty [a-z-]+ ",
            r"time|cleanup|padding))? after (?:the existing|each|every|the) ",
            r"(?:booking|reservation|appointment)"
        )
        .captures(clause)
        {
            if pad.replace(count(&buffer[1])? as usize).is_some() {
                return None;
            }
            continue;
        }
        let person = grammar!(
            r"(?:the )?([a-z0-9 '-]+?) (?:is free|can attend|is available|is ",
            r"open|available|free)(?: from)? ([\x20-\x7e]+)"
        )
        .captures(clause)?;
        let entity = person[1].to_ascii_lowercase();
        if entity.split(' ').any(|s| {
            matches!(
                s,
                "not"
                    | "never"
                    | "isn't"
                    | "except"
                    | "only"
                    | "neither"
                    | "or"
                    | "nor"
                    | "after"
                    | "before"
                    | "unless"
            )
        }) || !entities.insert(entity)
        {
            return None;
        }
        let times = person[2].to_ascii_lowercase();
        let active = if let Some((windows, unavailable)) = times.split_once(" except ") {
            let exception = grammar!(
                r"(?:for )?(?:(?:a |the )?(?:booking|appointment|reservation)(?: from)? )?([\x20-\x7e]+)"
            )
            .captures(unavailable)?;
            booked.extend(ranges(&exception[1])?);
            windows
        } else {
            &times
        };
        let mut available = [false; DAY];
        for window in ranges(active)? {
            available[window].fill(true);
        }
        for (result, ok) in common.iter_mut().zip(available) {
            *result &= ok;
        }
    }
    if entities.is_empty() || (pad.is_some() && booked.is_empty()) {
        return None;
    }
    for booking in booked {
        let end = booking.end.saturating_add(pad.unwrap_or_default()).min(DAY);
        common[booking.start..end].fill(false);
    }
    let mut run = 0;
    for (index, &ok) in common.iter().enumerate() {
        run = if ok { run + 1 } else { 0 };
        if run == n {
            let end = index + 1;
            return Some(format!("{}-{}", display(end - n)?, display(end)?));
        }
    }
    None
}

pub(super) fn transfer(head: &str, sheet: Sheet) -> Option<String> {
    let clauses = sentences(head);
    let [arrival, walks, instructions @ .., output] = clauses.as_slice() else {
        return None;
    };
    let time = grammar!(
        r"(?:(?:our |the |my )?[a-z]+ )?(?:arrives?|docks?|lands?|gets? in) at (\d\d?:\d\d)"
    )
    .captures(arrival)?;
    let legs = grammar!(
        r"allow ([a-z0-9]+) minutes? to (?:reach|walk to) (?:the )?([a-z-]+) ",
        r"(?:stop|station|platform),? (?:then |and )?([a-z0-9]+) minutes? to (?:walk|get) ",
        r"from (?:the )?([a-z-]+) to (?:the )?([a-z -]+)"
    )
    .captures(walks)?;
    if !legs[2].eq_ignore_ascii_case(&legs[4]) {
        return None;
    }
    let mut condition = None;
    let mut earliest = false;
    for line in instructions {
        if grammar!(
            r"(?:we |i |you )?can board at the exact minute (?:we |i |you )?reach the ",
            r"(?:stop|station|platform)|boarding at arrival is allowed"
        )
        .is_match(line)
        {
            if condition.replace(true).is_some() {
                return None;
            }
        } else if grammar!(r"departure must be (?:strictly )?after arrival").is_match(line) {
            if condition.replace(false).is_some() {
                return None;
            }
        } else {
            let c = grammar!(
                r"which ([a-z-]+) (?:gets (?:us|me) to|reaches) (?:the )?([a-z -]+) earliest"
            )
            .captures(line)?;
            if !c[1].eq_ignore_ascii_case(&legs[2]) || !c[2].eq_ignore_ascii_case(&legs[5]) {
                return None;
            }
            earliest = true;
        }
    }
    let spec = grammar!(
        r"(?:return|give|reply|output)(?: only| just)? (?:with )?(?:(?:the |its )?code and ",
        r"(?:the )?(?:([a-z -]+) )?arrival time as )?code hh:mm(?: only)?"
    )
    .captures(output)?;
    if !earliest
        || spec
            .get(1)
            .is_some_and(|m| !m.as_str().eq_ignore_ascii_case(&legs[5]))
    {
        return None;
    }
    let at = clock(&time[1])?.checked_add(count(&legs[1])? as usize)?;
    let after = count(&legs[3])? as usize;
    let inclusive = condition?;
    let key = sheet.key(&["route", "code", "id", &legs[2]])?;
    let departure = sheet.column(&["departs", "departure", "departure time"])?;
    let ride = sheet.column(&[
        "ride in minutes",
        "duration in minutes",
        "ride minutes",
        "duration (min)",
        "minutes",
    ])?;
    let mut best = Cheapest::default();
    for row in sheet.rows {
        let start = clock(&row[departure])?;
        let arrival = start
            .checked_add(count(&row[ride])? as usize)?
            .checked_add(after)?;
        if !identifier(&row[key]) || arrival >= DAY {
            return None;
        }
        if start > at || inclusive && start == at {
            best.offer(arrival as i64, &row[key]);
        }
    }
    let (arrival, id) = best.unique()?;
    Some(format!("{id} {}", display(arrival as usize)?))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{check, decline};
    #[test]
    fn windows_and_buffer() {
        let task="Find the earliest 30 minute meeting. Hall is available 09:00 to noon except 09:30 to 10:00. Jo is free 09:10-11:10. Sal can attend from 09:20-11:00. Leave 15 minutes after each booking. Give only HH:MM-HH:MM.";
        check(task, "10:15-10:45");
        decline(&task.replace("11:00", "10:44"));
        decline(&task.replace("Jo is free", "Jo is not free"));
        check(&task.replace("11:00", "10:45"), "10:15-10:45");
    }
    #[test]
    fn overlapping_and_adjacent_spans() {
        let case="Compute total downtime in minutes within 09:10-17:00. Give the number only.\nAPI outages: 08:00-10:30, 10:30-11:00\nWAN offline: 10:15-12:00 and 16:55-18:00";
        check(case, "175");
        decline(&case.replace("08:00", "25:30"));
        decline(&case.replace("total", "mean"));
    }
    #[test]
    fn transit_minimum_and_tie() {
        let case="I arrive at 09:00. Allow 5 minutes to walk to the train station and 4 minutes to walk from the train to the farm. Boarding at arrival is allowed. Which train reaches the farm earliest? Give only CODE HH:MM.\ncode,departs,minutes\nA,09:05,12\nB,09:11,3";
        check(case, "B 09:18");
        decline(&case.replace("09:11,3", "09:11,6"));
        check(&case.replace("09:11,3", "09:11,8"), "A 09:21");
        decline(&case.replace("09:05", "09:01").replace("09:11", "09:03"));
    }
}
