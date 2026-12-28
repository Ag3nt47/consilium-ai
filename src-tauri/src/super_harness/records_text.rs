//! Small text-edit instructions with checked anchors, chronological event
//! updates and inclusive page ranges with per-section rounding.
use super::{count, intervals::clock, number_only, sentences, words, BTreeMap, BTreeSet};

pub(super) fn paper(head: &str) -> Option<String> {
    let clauses = sentences(head);
    let [request, layout, instructions @ .., amount, format] = clauses.as_slice() else {
        return None;
    };
    if !number_only(format)
        || !instructions
            .iter()
            .all(|s| grammar!(r"(?:page )?ranges (?:include both ends|are inclusive)").is_match(s))
    {
        return None;
    }
    let spans = grammar!(
        r"(?:for each [a-z-]+, )?(?:print|copy) pages ([0-9a-z ,-]+?)(?: of (?:the |a ",
        r")?[a-z-]+)?(?:, (?:skipping|excluding|omitting) pages? ([0-9, and]+))?"
    )
    .captures(request)?;
    let spec = grammar!(
        r"(?:print|copy) (double|single)[ -]sided, (?:starting|start) each(?: of the ",
        r"([a-z0-9-]+))? (?:ranges?|sections?) on a (?:fresh|new) sheet"
    )
    .captures(layout)?;
    let copies = grammar!(
        r"how many sheets(?: of paper)? (?:will|do) ([a-z0-9-]+) (?:complete ",
        r")?(?:packets|copies|sets|participants) (?:use|need|require)"
    )
    .captures(amount)?;
    let per_sheet = if spec[1].eq_ignore_ascii_case("double") {
        2
    } else {
        1
    };
    let split = |s: &str| {
        s.to_ascii_lowercase()
            .replace(", and ", ",")
            .replace(" and ", ",")
    };
    let mut skip = BTreeSet::new();
    if let Some(exclude) = spans.get(2) {
        for page in split(exclude.as_str()).split(',') {
            if !skip.insert(count(page.trim())?) {
                return None;
            }
        }
    }
    let (mut last, mut total, mut sections) = (0u32, 0u64, 0u32);
    for piece in split(&spans[1]).split(',') {
        let item = grammar!(r"(\d+)(?: through | to |-)(\d+)").captures(piece.trim())?;
        let (a, b) = (count(&item[1])?, count(&item[2])?);
        if b < a || a <= last {
            return None;
        }
        last = b;
        let remain = b - a + 1 - u32::try_from(skip.range(a..=b).count()).ok()?;
        skip.retain(|n| *n < a || *n > b);
        total += u64::from(remain.div_ceil(per_sheet));
        sections += 1;
    }
    if !skip.is_empty() {
        return None;
    }
    if let Some(n) = spec.get(2) {
        if count(n.as_str())? != sections {
            return None;
        }
    }
    Some(total.checked_mul(count(&copies[1])?.into())?.to_string())
}

pub(super) fn initials(head: &str, caption: &str) -> Option<String> {
    let clauses = sentences(head);
    let [intro @ .., change, omit, preserve, spec] = clauses.as_slice() else {
        return None;
    };
    if intro.len() > 1
        || intro.first().is_some_and(|s| {
            !grammar!(
                r"(?:anonymize|anonymise|redact) (?:this|the) (?:caption|text|line)(?: for (?:the ",
                r"|our )?[a-z -]+)?"
            )
            .is_match(s)
        })
        || !grammar!(r"(?:omit|skip|ignore) (?:all )?middle names").is_match(omit)
        || !grammar!(
            r"(?:leave|keep) (?:the )?(?:venue|location|place)(?: and (?:all )?other text)? ",
            r"(?:unchanged|as is)"
        )
        .is_match(preserve)
        || !grammar!(
            r"(?:give|return|write|output)(?: just| only)? (?:the )?(?:revised |updated ",
            r")?(?:text|caption|line)"
        )
        .is_match(spec)
    {
        return None;
    }
    let punctuation = grammar!(
        r"(?:replace|substitute) each (?:full )?name with (?:the )?initials of (?:the )?first ",
        r"and last names?, each followed by a (?:period|dot), with (no|one) space between them"
    )
    .captures(change)?;
    let gap = if punctuation[1].eq_ignore_ascii_case("no") {
        ""
    } else {
        " "
    };
    let (names, place) = caption
        .split_once(" at ")
        .or_else(|| caption.split_once(" in "))?;
    if !words(place) || place.contains(" and ") || place.contains(" at ") {
        return None;
    }
    let rest = caption.get(names.len()..)?;
    let mut people = names;
    let mut out = String::new();
    loop {
        let end = [", and ", ", ", " and ", " & "]
            .into_iter()
            .filter_map(|s| people.find(s).map(|i| (i, s)))
            .min_by_key(|v| v.0);
        let name = &people[..end.map_or(people.len(), |x| x.0)];
        let pieces = name.split(' ').collect::<Vec<_>>();
        if !(2..=5).contains(&pieces.len())
            || !pieces.iter().all(|s| {
                grammar!(r"[a-z][a-z'-]*").is_match(s) && s.as_bytes()[0].is_ascii_uppercase()
            })
        {
            return None;
        }
        out.push_str(&format!(
            "{}.{}{}.",
            &pieces[0][..1],
            gap,
            &pieces.last()?[..1]
        ));
        let Some((i, sep)) = end else {
            break;
        };
        out.push_str(sep);
        people = &people[i + sep.len()..];
    }
    out.push_str(rest);
    Some(out)
}

// A closed vocabulary prevents silently guessing an inflection in an
// unfamiliar headline. The verb is the edited word's explicit anchor.
fn past(verb: &str) -> Option<String> {
    let lower = verb.to_ascii_lowercase();
    let form = match lower.as_str() {
        "win" | "wins" => "won",
        "lose" | "loses" => "lost",
        "take" | "takes" => "took",
        "lead" | "leads" => "led",
        "break" | "breaks" => "broke",
        "make" | "makes" => "made",
        "bring" | "brings" => "brought",
        "buy" | "buys" => "bought",
        "run" | "runs" => "ran",
        "set" | "sets" => "set",
        "beat" | "beats" => "beat",
        "build" | "builds" => "built",
        "begin" | "begins" => "began",
        "hold" | "holds" => "held",
        "sell" | "sells" => "sold",
        "send" | "sends" => "sent",
        "see" | "sees" => "saw",
        "meet" | "meets" => "met",
        "sign" | "signs" => "signed",
        "open" | "opens" => "opened",
        "close" | "closes" => "closed",
        "earn" | "earns" => "earned",
        "claim" | "claims" => "claimed",
        "launch" | "launches" => "launched",
        "host" | "hosts" => "hosted",
        "secure" | "secures" => "secured",
        "join" | "joins" => "joined",
        "finish" | "finishes" => "finished",
        "start" | "starts" => "started",
        "complete" | "completes" => "completed",
        _ => return None,
    };
    Some(if verb == verb.to_ascii_uppercase() {
        form.to_ascii_uppercase()
    } else if verb.as_bytes().first()?.is_ascii_uppercase() {
        format!("{}{}", form[..1].to_ascii_uppercase(), &form[1..])
    } else {
        form.to_owned()
    })
}

pub(super) fn edit(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [intro @ .., action, keep, spec] = clauses.as_slice() else {
        return None;
    };
    if intro.len() > 1
        || intro.first().is_some_and(|s| {
            !grammar!(
                r"(?:prepare|write|edit|revise) (?:the|this) (?:final ",
                r")?(?:caption|headline|title|text)(?: from (?:the )?[a-z -]+)?"
            )
            .is_match(s)
        })
        || !grammar!(r"(?:keep|leave) all other words (?:in order|as is|unchanged)").is_match(keep)
        || !grammar!(
            r"(?:give|return|write|output)(?: just| only)? (?:the )?(?:revised |updated ",
            r")?(?:text|caption|headline|title)(?: without (?:quotation marks|quotes))?"
        )
        .is_match(spec)
    {
        return None;
    }
    let op=grammar!(r"(?:(?:remove|strip|drop) (?:the )?(bracketed|leading bracketed) (?:[a-z-]+ )?(?:tag|prefix|label), )?",
        r"replace (?:the )?word (after|before) ['\x22]([a-z-]+)['\x22] with ['\x22]([a-z-]+)['\x22]",
        r"(,? and (?:change|convert|put) (?:the )?verb (?:to|in) (?:the )?past tense)?").captures(action)?;
    let text = if op.get(1).is_some() {
        let (tag, rest) = data.strip_prefix('[')?.split_once("] ")?;
        if !words(tag) {
            return None;
        }
        rest
    } else {
        data
    };
    if !text.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'\'' | b'.' | b',' | b'!' | b':')
    }) {
        return None;
    }
    let mut tokens = text.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let mut anchors = tokens
        .iter()
        .enumerate()
        .filter(|(_, s)| s.eq_ignore_ascii_case(&op[3]));
    let i = anchors.next()?.0;
    if anchors.next().is_some() {
        return None;
    }
    let target = if op[2].eq_ignore_ascii_case("after") {
        i + 1
    } else {
        i.checked_sub(1)?
    };
    if !words(tokens.get(target)?) {
        return None;
    }
    tokens[target] = op[4].to_owned();
    if op.get(5).is_some() {
        tokens[i] = past(&tokens[i])?;
    }
    Some(tokens.join(" "))
}

struct Event<'a> {
    name: &'a str,
    topic: &'a str,
    room: &'a str,
    time: usize,
}
impl<'a> Event<'a> {
    fn initial(line: &'a str) -> Option<Self> {
        let parts = sentences(line);
        let [initial, label @ ..] = parts.as_slice() else {
            return None;
        };
        let entry = grammar!(
            r"(?:the )?([a-z0-9 '-]+?) (?:is|starts|will be) in (?:room )?([a-z0-9 -]+?) at ",
            r"(\d\d?:\d\d)"
        )
        .captures(initial)?;
        let topic = entry.get(1)?.as_str();
        let name = match label {
            [] => topic,
            [s] => grammar!(
                r"(?:call|label|name) it ([a-z0-9 '-]+?)(?: on (?:the )?(?:sign|schedule|board))?"
            )
            .captures(s)?
            .get(1)?
            .as_str(),
            _ => return None,
        };
        Some(Self {
            name,
            topic,
            room: entry.get(2)?.as_str(),
            time: clock(&entry[3])?,
        })
    }
    fn update(&mut self, line: &'a str) -> Option<()> {
        let parts = sentences(line);
        let [context @ .., change] = parts.as_slice() else {
            return None;
        };
        match context {
            [] => (),
            [s] => {
                let notice =
                    grammar!(r"([a-z0-9 -]+?) is (?:needed|reserved) for (?:a |an |the )?[a-z -]+")
                        .captures(s)?;
                if !self.room.eq_ignore_ascii_case(&notice[1]) {
                    return None;
                }
            }
            _ => return None,
        }
        let action = grammar!(
            r"(?:move|relocate|switch) (?:the )?([a-z0-9 '-]+?) (?:back )?to (?:room )?([a-z0-9 ",
            r"-]+?)(?:,? (?:and )?((?:push|move|bring|keep|keeping|at|delay) [\x20-\x7e]+))?"
        )
        .captures(change)?;
        let subject = &action[1];
        if ![
            self.name,
            self.topic,
            self.topic.split_ascii_whitespace().last()?,
            "it",
            "event",
        ]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(subject))
        {
            return None;
        }
        self.room = action.get(2)?.as_str();
        if self.room.split_ascii_whitespace().any(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "and" | "or" | "at" | "if" | "but" | "except" | "unless" | "instead" | "not"
            )
        }) {
            return None;
        }
        if let Some(spec) = action.get(3) {
            let spec = spec.as_str();
            if let Some(t) = spec.strip_prefix("at ") {
                self.time = clock(t)?;
            } else if !grammar!(
                r"(?:keep|keeping) (?:the )?(?:same|updated|later|new|current) time"
            )
            .is_match(spec)
            {
                let shift=grammar!(
r"(push (?:it )?back|move (?:it )?back|delay(?: it)?|move (?:it )?earlier|bring (?:it ",
r")?forward) (?:by )?([a-z0-9-]+) (minutes?|hours?)"
).captures(spec)?;
                let amount = (count(&shift[2])? as usize).checked_mul(
                    if shift[3].to_ascii_lowercase().starts_with("hour") {
                        60
                    } else {
                        1
                    },
                )?;
                let action = shift[1].to_ascii_lowercase();
                self.time = if action.ends_with("earlier") || action.ends_with("forward") {
                    self.time.checked_sub(amount)?
                } else {
                    self.time.checked_add(amount)?
                };
            }
        }
        (self.time < 1440 && words(self.room)).then_some(())
    }
}

pub(super) fn event(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [request, spec] = clauses.as_slice() else {
        return None;
    };
    if !grammar!(
        r"(?:update|prepare|build|rebuild) (?:the |our )?(?:[a-z-]+ )?(?:schedule|sign|board) ",
        r"from (?:these|the) (?:messages|notes|updates) in (?:time|chronological) order"
    )
    .is_match(request)
        || !grammar!(
            r"(?:give|return|output|reply)(?: just| only)? (?:the )?(?:final ",
            r")?(?:sign|schedule|board) (?:as |in (?:the )?format )?event / room / hh:mm(?:,? ",
            r"using the room name alone)?"
        )
        .is_match(spec)
    {
        return None;
    }
    let mut history = BTreeMap::new();
    for row in data.lines() {
        let (t, msg) = row.split_once(' ')?;
        if history.insert(clock(t)?, msg.trim()).is_some() {
            return None;
        }
    }
    let mut lines = history.into_values();
    let mut event = Event::initial(lines.next()?)?;
    for msg in lines {
        event.update(msg)?;
    }
    Some(format!(
        "{} / {} / {:02}:{:02}",
        event.name,
        event.room,
        event.time / 60,
        event.time % 60
    ))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{check, decline};
    #[test]
    fn section_rounding() {
        let case="Print pages 1-6, 10-12, 16-17, omitting pages 4 and 6. Print double-sided, start each section on a new sheet. How many sheets do 3 sets use? Give only the number.";
        check(case, "15");
        check(&case.replace("double-", "single-"), "27");
        decline(&case.replace("4 and 6", "4 and 7"));
        decline(&case.replace("10-12", "6-11"));
    }
    #[test]
    fn bounded_text_edits() {
        let task="Drop the bracketed label, replace the word after 'takes' with 'city' and put the verb in past tense. Leave all other words unchanged. Give only the title.\n[News] James takes second prize";
        check(task, "James took city prize");
        decline(&task.replace("second prize", "second prize takes"));
        let caption="Replace each name with initials of first and last names, each followed by a dot, with no space between them. Skip middle names. Keep the location as is. Return only the text.\nEna Jo Lee & Kyle Yu in Oak Center";
        check(caption, "E.L. & K.Y. in Oak Center");
        decline(&caption.replace("Kyle Yu", "Kyle"));
    }
    #[test]
    fn chronological_edits() {
        let task="Prepare the schedule from the updates in chronological order. Return only the schedule as Event / Room / HH:MM.\n12:30 Move Code Club to blue and delay it by fifty minutes.\n11:15 Code Club starts in green at 16:20.\n13:00 Move it to Lounge, keeping the updated time.";
        check(task, "Code Club / Lounge / 17:10");
        decline(&task.replace("13:00", "12:30"));
        decline(&task.replace("Move Code Club", "Move Dance Club"));
    }
}
