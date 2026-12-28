//! Bind the actors and units in a word problem before constructing an
//! arithmetic expression. Only validated quantities reach the exact evaluator.
use super::{discrete::numeric_body, exact, word_math::number};
use regex::Regex;
use std::sync::LazyLock;

macro_rules! fields {
    ($input:expr, $($pattern:literal),+ $(,)?) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(r"\A", $($pattern,)+ r"\z")).unwrap()
        });
        RE.captures($input).map(|c| c.extract().1)
    }};
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 1024 || !task.is_ascii() {
        return None;
    }
    let lower = task.to_ascii_lowercase();
    if ![
        "probability",
        "hour",
        "minute",
        "second",
        "day",
        "mph",
        "km/h",
        "straight line",
        "straight-line",
        "displacement",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return None;
    }
    let text = lower
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" half an hour", " 0.5 hours");
    let body = numeric_body(&text)
        .or_else(|| format_body(&text))
        .unwrap_or_else(|| text.strip_suffix(['?', '.']).unwrap_or(&text));
    let format = &text[body.len()..];
    if format.contains("currency") || format.contains("index") || format.contains("score") {
        return None;
    }
    let body = body.strip_prefix("if ").unwrap_or(body);
    let [facts, query] = fields!(
        body,
        r"(.+?)[.,;] ((?:(?:at (?:the same|this) rate|at these constant rates|working together|if they work together|using a flat map|on a flat map), )?",
        r"(?:how|what|find|calculate) .+)"
    )?;
    let (expression, whole_items) = if query.contains("probability") {
        (
            probability(facts, query).or_else(|| conditional_pair(facts, query))?,
            false,
        )
    } else if query.contains("straight line")
        || query.contains("straight-line")
        || query.contains("displacement")
    {
        (displacement(facts, query)?, false)
    } else if query.contains("rooms") {
        let rooms = room_count(facts, query)?;
        return Some(if format.contains("fraction") {
            format!("{rooms}/1")
        } else {
            rooms.to_string()
        });
    } else if facts.contains("runs alone") || facts.contains("works alone") {
        (staggered(facts, query)?, false)
    } else if facts.contains("mph")
        || facts.contains("/h")
        || facts.contains("per hour")
        || facts.contains(" km ")
        || facts.contains(" kilometer")
        || facts.contains(" kilometre")
        || facts.contains(" mile")
    {
        (trip(facts, query)?, false)
    } else {
        production(facts, query).or_else(|| together(facts, query).map(|expr| (expr, false)))?
    };
    let result = if format.contains("fraction") {
        exact::solve(&format!("{expression}? Reduced fraction."))?
    } else {
        exact::solve(&expression)?
    };
    let integer = ["integer", "whole", "digits", "count"]
        .iter()
        .any(|s| format.contains(s));
    if result.starts_with('-')
        || (integer && result.contains(['.', '/']))
        || (whole_items && result.contains(['.', '/']) && !result.ends_with("/1"))
        || (format.contains("positive") && result == "0")
        || (format.contains("decimal") && result.contains('/'))
    {
        return None;
    }
    Some(result)
}

fn format_body(text: &str) -> Option<&str> {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:(?:answer|give|reply|respond|return|output|write|express|provide)(?: only)?",
            r"(?: (?:your|the) (?:answer|probability))?(?: with| as)? )?(?:(?:only|just) )?(?:a |the )?",
            r"(?:decimal(?: number)?|(?:reduced |simplified |common )?fraction(?: in (?:lowest terms|simplest form))?(?: as a/b| in the form a/b)?)",
            r"(?: only| alone)?$"
        ))
        .unwrap()
    });
    let text = text.trim_end_matches(['.', '!']);
    if let Some((body, suffix)) = text.rsplit_once(['?', '.']) {
        if FORMAT.is_match(suffix.trim()) {
            return Some(body.trim());
        }
    }
    let (body, suffix) = text.strip_suffix('?')?.rsplit_once(" as ")?;
    FORMAT.is_match(suffix).then_some(body)
}

fn positive(s: &str) -> Option<u64> {
    number(s).filter(|n| *n != 0)
}

fn amount(s: &str) -> Option<u64> {
    if matches!(s, "a" | "an") {
        Some(1)
    } else {
        positive(s)
    }
}

fn measure(s: &str) -> Option<String> {
    if let Some(n) = amount(s) {
        return Some(n.to_string());
    }
    let (a, b) = s.split_once('.')?;
    (!a.is_empty()
        && !b.is_empty()
        && s.len() <= 20
        && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
        && s.bytes().any(|c| matches!(c, b'1'..=b'9')))
    .then(|| s.to_owned())
}

fn seconds(unit: &str) -> Option<u64> {
    match unit {
        "second" | "seconds" => Some(1),
        "minute" | "minutes" => Some(60),
        "hour" | "hours" => Some(3600),
        "day" | "days" => Some(86400),
        _ => None,
    }
}

fn same(a: &str, b: &str) -> bool {
    a == b || a.strip_suffix('s') == Some(b) || b.strip_suffix('s') == Some(a)
}

// No implicit conversion between a working day and a clock duration.
fn work_scale(unit: &str, base: &str) -> Option<u64> {
    if same(unit, "day") != same(base, "day") {
        return None;
    }
    seconds(unit)
}

// A fixed output per worker per unit of time. Solve for exactly one missing
// quantity. The flag requires whole workers and products, but allows
// fractional durations.
fn production(facts: &str, query: &str) -> Option<(String, bool)> {
    let [workers, actor, action, count, product, duration, unit] = fields!(
        facts,
        r"([a-z0-9-]+) (?:identical )?([a-z]+) (?:can )?",
        r"(make|produce|build|print|pack|paint|assemble|bake|process|write|sew|fill|read|dig|finish|complete|do)s? ",
        r"([a-z0-9-]+) ([a-z]+) in ([a-z0-9.-]+) ([a-z]+)(?: at a constant rate)?"
    )?;
    let (workers, count, duration, scale) = (
        amount(workers)?,
        amount(count)?,
        measure(duration)?,
        seconds(unit)?,
    );
    if same(actor, product) || seconds(product).is_some() || seconds(actor).is_some() {
        return None;
    }
    let query = query
        .strip_prefix("at the same rate, ")
        .or_else(|| query.strip_prefix("at this rate, "))
        .unwrap_or(query);
    let query = query
        .strip_suffix(" at the same rate")
        .or_else(|| query.strip_suffix(" at this rate"))
        .unwrap_or(query);
    let rate = format!("({count} / {workers} / {duration} / {scale})");
    let bound = |person: &str, verb: &str, item: &str| {
        let job = |v: &str| matches!(v, "do" | "complete" | "finish");
        same(person, actor)
            && same(product, item)
            && (verb == action || (matches!(product, "job" | "task") && job(verb) && job(action)))
    };
    let target = |n: &str| match n {
        "the same" | "the" if count == 1 => Some(1),
        _ => amount(n),
    };
    let expression = if let Some([item, n, person, verb, t, time]) = fields!(
        query,
        r"how many ([a-z]+) (?:can|will|would|do|could) ([a-z0-9-]+) ([a-z]+) ",
        r"([a-z]+) in ([a-z0-9.-]+) ([a-z]+)"
    ) {
        if !bound(person, verb, item) {
            return None;
        }
        format!(
            "{} * {} * {} * {rate}",
            amount(n)?,
            measure(t)?,
            work_scale(time, unit)?
        )
    } else if let Some([person, verb, n, item, t, time]) = fields!(
        query,
        r"how many ([a-z]+) (?:are|would be|will be) (?:needed|required) to ",
        r"([a-z]+) (the same|[a-z0-9-]+) ([a-z]+) in ([a-z0-9.-]+) ([a-z]+)"
    ) {
        if !bound(person, verb, item) {
            return None;
        }
        format!(
            "{} / {} / {} / {rate}",
            target(n)?,
            measure(t)?,
            work_scale(time, unit)?
        )
    } else {
        let [asked, n, person, verb, quantity, item] = fields!(
            query,
            r"how (long|many [a-z]+) (?:will|would|does) it take (?:for )?",
            r"([a-z0-9-]+) ([a-z]+) to ([a-z]+) (the same|[a-z0-9-]+) ([a-z]+)"
        )
        .or_else(|| {
            fields!(
                query,
                r"how (long|many [a-z]+) (?:will|would|do) ([a-z0-9-]+) ([a-z]+) ",
                r"(?:take|need) to ([a-z]+) (the same|[a-z0-9-]+) ([a-z]+)"
            )
        })?;
        if !bound(person, verb, item) {
            return None;
        }
        let scale = work_scale(asked.strip_prefix("many ").unwrap_or(unit), unit)?;
        return Some((
            format!("{} / {} / {rate} / {scale}", target(quantity)?, amount(n)?),
            false,
        ));
    };
    Some((expression, true))
}

// A worker may finish the whole batch before help arrives. Bind products,
// actions and their units, then account for the solo prefix exactly.
fn staggered(facts: &str, query: &str) -> Option<String> {
    let [actor, verb, n, product, ta, ua, other, m, item, tb, ub, who, lead, period, work] = fields!(
        facts,
        r"(?:one|a|an) ([a-z]+) (processes|prints|packs|scans|makes|fills|produces) ([a-z0-9-]+) ([a-z]+) in ([a-z0-9.-]+) ([a-z]+)",
        r",? (?:and|while) another ([a-z]+) ([a-z0-9-]+)((?: [a-z]+)?) in ([a-z0-9.-]+) ([a-z]+)\. ",
        r"the (first|second) (?:runs|works) alone for ([a-z0-9.-]+) ([a-z]+),? then both (?:run|work) together on (?:different|separate) ([a-z]+)"
    )?;
    let [unit, action, total, goal] = fields!(
        query,
        r"(?:at these constant rates, )?how many ([a-z]+) (?:in total )?will it take to ([a-z]+) ([a-z0-9-]+) ([a-z]+)(?: in total)?"
    )?;
    let activity = if verb == "processes" {
        "process"
    } else {
        verb.strip_suffix('s')?
    };
    let actor_action = match actor {
        "printer" => "print",
        "scanner" => "scan",
        "packer" => "pack",
        "filler" => "fill",
        _ => "process",
    };
    if verb != other
        || !(activity == action || (activity == "process" && action == actor_action))
        || (!item.is_empty() && !same(item.trim(), product))
        || !same(work, product)
        || !same(goal, product)
        || seconds(product).is_some()
    {
        return None;
    }
    let rate = |n: &str, t: &str, u: &str| {
        Some(format!(
            "({} / {} / {})",
            positive(n)?,
            measure(t)?,
            work_scale(u, ua)?
        ))
    };
    let a = rate(n, ta, ua)?;
    let b = rate(m, tb, ub)?;
    let first = if who == "first" { &a } else { &b };
    let lag = format!("({} * {})", measure(lead)?, work_scale(period, ua)?);
    let quota = positive(total)?;
    let left = format!("({quota} - {lag} * {first})");
    let elapsed = if exact::solve(&left)?.starts_with('-') {
        format!("({quota} / {first})")
    } else {
        format!("({lag} + {left} / ({a} + {b}))")
    };
    Some(format!("{elapsed} / {}", work_scale(unit, ua)?))
}

// Two independent workers can combine their individual job rates. Never
// sum completion times or mix the durations of two different jobs.
fn together(facts: &str, query: &str) -> Option<String> {
    let [first, verb, job, t1, u1, second, action2, t2, u2] = fields!(
        facts,
        r"([a-z]+|(?:pipe|worker|pump|machine) [a-z]|(?:one|a) (?:pipe|pump)) (?:alone )?(?:can )?",
        r"(do|finish|complete|fill) (?:a|the|one) (job|task|tank|pool) in ([a-z0-9.-]+) ([a-z]+)(?: alone)?",
        r"(?:[.,;] |,? and |,? while )",
        r"([a-z]+|(?:pipe|worker|pump|machine) [a-z]|another (?:pipe|pump)) (?:alone )?(?:can )?",
        r"((?:(?:do|finish|complete|fill) (?:it|(?:the |the same )?(?:job|task|tank|pool)) )?)",
        r"in ([a-z0-9.-]+) ([a-z]+)(?: alone)?"
    )?;
    let filling = matches!(job, "tank" | "pool");
    let valid_action = |action: &str, object: &str| {
        (action == "fill") == filling
            && (object == "it" || object.split_whitespace().last() == Some(job))
    };
    if first == second
        || (verb == "fill") != filling
        || (!action2.is_empty()
            && !action2
                .split_once(' ')
                .is_some_and(|(v, obj)| valid_action(v, obj.trim())))
        || [first, second]
            .iter()
            .any(|&s| matches!(s, "he" | "she" | "it" | "they" | "nobody" | "none"))
    {
        return None;
    }
    let [prefix, asked, who, operation, suffix] = fields!(
        query,
        r"((?:working together, |if they work together, )?)how (long|many [a-z]+) ",
        r"(?:will|would|does|do) (it take(?: (?:for )?(?:them|both (?:pipes|pumps|machines|workers)))?|they (?:take|need)|they)",
        r"((?: (?:to )?(?:do|finish|complete|fill) (?:it|the (?:job|task|tank|pool)))?)",
        r"((?: together| working together| if they work together)?)"
    )?;
    if let Some((_, group)) = who.split_once("both ") {
        let noun = group.strip_suffix('s')?;
        if ![first, second]
            .iter()
            .all(|s| s.split_whitespace().any(|w| w == noun))
        {
            return None;
        }
    } else if prefix.is_empty() && suffix.is_empty() {
        return None;
    }
    if !operation.is_empty() {
        let operation = operation.trim();
        let (v, obj) = operation
            .strip_prefix("to ")
            .unwrap_or(operation)
            .split_once(' ')?;
        if !valid_action(v, obj) {
            return None;
        }
    } else if who == "they" {
        return None;
    }
    let scale = match asked.strip_prefix("many ") {
        Some(unit) => work_scale(unit, u1)?,
        None if same(u1, u2) => seconds(u1)?,
        _ => return None,
    };
    Some(format!(
        "1 / (1 / {} / {} + 1 / {} / {}) / {scale}",
        measure(t1)?,
        seconds(u1)?,
        measure(t2)?,
        work_scale(u2, u1)?
    ))
}

// Distances and speeds must all refer to the same length unit. Normalize
// elapsed time to hours before computing total distance / total time.
fn trip(facts: &str, query: &str) -> Option<String> {
    let normalize = |s: &str| {
        s.replace("kilometres", "km")
            .replace("kilometers", "km")
            .replace("kilometer", "km")
            .replace("kilometre", "km")
            .replace("miles per hour", "mph")
            .replace("km per hour", "km/h")
    };
    let facts = normalize(facts);
    let query = normalize(query);
    if query.contains("catch") || query.contains("overtake") {
        return pursuit(&facts, &query);
    }
    let [actor, action, legs] = fields!(
        &facts,
        r"(?:a |an |the )?([a-z]+) ",
        r"(goes|went|drives?|drove|travels?|traveled|travelled|rides?|rode|walks?|walked|runs?|ran|cycles?|cycled) (.+)"
    )?;
    if query.contains("round trip") || query.contains("round-trip") {
        return round_trip(legs, &query);
    }
    let verb = match action {
        "goes" | "went" => "go",
        "drove" => "drive",
        "traveled" | "travelled" => "travel",
        "rode" => "ride",
        "walked" => "walk",
        "ran" => "run",
        "cycled" => "cycle",
        s => s.strip_suffix('s').unwrap_or(s),
    };
    static SEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:,? (?:and )?then |,? and |\. it then |\. then it )").unwrap()
    });
    let mut distance = Vec::new();
    let mut hours = Vec::new();
    let mut length_unit = None;
    for leg in SEP.split(legs) {
        let leg = leg
            .strip_prefix(action)
            .and_then(|s| s.strip_prefix(' '))
            .unwrap_or(leg);
        let (unit, d, t) = segment(leg)?;
        if length_unit.replace(unit).is_some_and(|prev| prev != unit) {
            return None;
        }
        distance.push(d);
        hours.push(t);
    }
    if distance.len() < 2 {
        return None;
    }
    let distance = distance.join(" + ");
    let hours = hours.join(" + ");
    let unit = length_unit?;
    let speed_unit = if unit == "km" { "km/h" } else { "mph" };
    let person = |who: &str| matches!(who, "it" | "they" | "he" | "she") || who == actor;
    if let Some([whose, speed]) = fields!(
        &query,
        r"(?:what (?:is|was)|calculate|find) (the|its|his|her|their|the [a-z]+'s) ",
        r"(?:overall )?average speed(?: (?:for|over|during|of) the (?:whole |entire )?(?:trip|journey))?",
        r"((?: in (?:mph|km/h))?)"
    ) {
        if (!speed.is_empty() && speed.strip_prefix(" in ") != Some(speed_unit))
            || (whose.ends_with("'s") && whose != format!("the {actor}'s"))
        {
            return None;
        }
        return Some(format!("({distance}) / ({hours})"));
    }
    if let Some([requested]) = fields!(
        &query,
        r"(?:what (?:is|was)|calculate|find) the total distance(?: traveled| travelled| covered)?",
        r"((?: in (?:miles|km))?)"
    ) {
        return (requested.is_empty() || requested.strip_prefix(" in ") == Some(unit))
            .then_some(distance);
    }
    let [requested, who, motion] = fields!(
        &query,
        r"how (far|many (?:miles|km)) (?:does|did|will|do) (?:the )?([a-z]+) ",
        r"([a-z]+)(?: in total| altogether| in all)?"
    )?;
    (person(who)
        && (motion == verb || motion == "travel")
        && (requested == "far" || requested.strip_prefix("many ") == Some(unit)))
    .then_some(distance)
}

fn distance_unit(speed: &str) -> &'static str {
    if speed == "mph" {
        "miles"
    } else {
        "km"
    }
}

// Same origin, direction and constant speeds. Use the second traveller's
// departure as the time origin. Negative/zero closing rates have no solution.
fn pursuit(facts: &str, query: &str) -> Option<String> {
    let [first, u, lag, period, second, v] = fields!(
        facts,
        r"two [a-z]+ (?:follow the same (?:road|route|path)|travel in the same direction) from the same (?:starting point|place|origin)\. ",
        r"the first (?:travels|rides|runs|walks|drives|moves) at ([a-z0-9.-]+) (km/h|mph)(?:[.,;] (?:and )?| and )",
        r"the second (?:starts|leaves|sets off|departs) ([a-z0-9.-]+) (seconds?|minutes?|hours?) later at ([a-z0-9.-]+) (km/h|mph)",
        r"(?:\. (?:both keep their speeds constant|both travel at constant speeds))?"
    )?;
    let [unit] = fields!(
        query,
        r"how (far|many km|many miles) from the (?:start|origin|starting point) (?:does|will) the second ",
        r"(?:catch(?: up (?:to|with))?|overtake) the first"
    )?;
    if u != v || (unit != "far" && unit.strip_prefix("many ")? != distance_unit(u)) {
        return None;
    }
    let (a, b, dt) = (measure(first)?, measure(second)?, measure(lag)?);
    Some(format!(
        "{a} * {dt} * {} / 3600 / ({b} - {a}) * {b}",
        seconds(period)?
    ))
}

// A return along the same route doubles distance, but each leg contributes
// its own time. Only include the stop if the question explicitly asks.
fn round_trip(legs: &str, query: &str) -> Option<String> {
    let [distance, unit, first, u, pause, period, second, v] = fields!(
        legs,
        r"([a-z0-9.-]+) (km|miles?)(?: to (?:a |the )?[a-z]+)? at ([a-z0-9.-]+) (mph|km/h), ",
        r"(?:waits|stops|rests|pauses) (?:for )?([a-z0-9.-]+) (seconds?|minutes?|hours?), (?:and )?(?:then )?",
        r"(?:returns|(?:travels|walks|rides|cycles|drives|runs|goes) back) (?:by|along|via) the same route at ([a-z0-9.-]+) (mph|km/h)"
    )?;
    let [speed, choice] = fields!(
        query,
        r"(?:what is|find|calculate) the (?:overall )?average speed((?: in (?:km/h|mph))?) ",
        r"(?:for|over) the (?:whole |entire )?round[ -]trip,? (including|excluding) the (?:stop|wait|pause|break)"
    )?;
    if !same(unit, distance_unit(u))
        || u != v
        || (!speed.is_empty() && speed.strip_prefix(" in ")? != u)
    {
        return None;
    }
    let d = measure(distance)?;
    let wait = measure(pause)?;
    let scale = if choice == "including" {
        seconds(period)?
    } else {
        0
    };
    Some(format!(
        "2 * {d} / ({d} / {} + {d} / {} + {wait} * {scale} / 3600)",
        measure(first)?,
        measure(second)?
    ))
}

// Signed perpendicular components on a plane. Restrict to integral roots
// so this path never chooses a rounding policy for the caller.
fn displacement(facts: &str, query: &str) -> Option<String> {
    let [legs] = fields!(
        facts,
        r"(?:a |an |the )?[a-z]+ (?:travels?|moves?|walks?|runs?|goes|sails?|flies|drives?) (.+?)",
        r"(?: (?:across|on) (?:a |the )?[a-z]+)?"
    )?;
    let [asked] = fields!(
        query,
        r"(?:(?:using|on) a flat map, )?how many ([a-z]+) (?:would|does|will) (?:it|they|she|he) ",
        r"(?:have|need) to (?:travel|go|walk|move|sail|drive|fly) in a straight line to return to (?:the|its|their) (?:starting point|start|origin)"
    ).or_else(|| fields!(
        query,
        r"(?:what is|find|calculate) (?:the|its|their) (?:straight-line distance (?:from|to) the (?:start|starting point|origin)|(?:net )?displacement magnitude|magnitude of (?:the |its )?(?:net )?displacement) in ([a-z]+)"
    ))?;
    let unit = |s: &str| match s {
        "km" | "kilometers" | "kilometres" => Some((true, 1000)),
        "m" | "meters" | "metres" => Some((true, 1)),
        "mile" | "miles" => Some((false, 1)),
        _ => None,
    };
    let (metric, output) = unit(asked)?;
    let mut xy = [0i128; 2];
    let legs = legs
        .replace(", and ", ", ")
        .replace(" and ", ", ")
        .replace(", then ", ", ")
        .replace(" then ", ", ");
    for leg in legs.split(", ") {
        let [d, u, direction] = fields!(
            leg,
            r"([a-z0-9-]+) ([a-z]+) (?:due )?(north|south|east|west)"
        )?;
        let (is_metric, scale) = unit(u)?;
        if is_metric != metric {
            return None;
        }
        let delta = i128::from(positive(d)?) * i128::from(scale);
        let axis = usize::from(matches!(direction, "north" | "south"));
        xy[axis] += if matches!(direction, "west" | "south") {
            -delta
        } else {
            delta
        };
    }
    let [x, y] = xy;
    let square = x.checked_mul(x)?.checked_add(y.checked_mul(y)?)?;
    let root = square.isqrt();
    (root * root == square).then(|| format!("{root} / {output}"))
}

fn segment(leg: &str) -> Option<(&'static str, String, String)> {
    let elapsed = |t: &str, u: &str| Some(format!("{} * {} / 3600", measure(t)?, seconds(u)?));
    if let Some([speed, unit, time, period]) = fields!(
        leg,
        r"(?:at )?([a-z0-9.-]+) (mph|km/h) for ([a-z0-9.-]+) ([a-z]+)"
    )
    .or_else(|| {
        let [t, u, s, v] = fields!(
            leg,
            r"(?:for )?([a-z0-9.-]+) ([a-z]+) at ([a-z0-9.-]+) (mph|km/h)"
        )?;
        seconds(u).map(|_| [s, v, t, u])
    }) {
        let hours = elapsed(time, period)?;
        return Some((
            distance_unit(unit),
            format!("{} * {hours}", measure(speed)?),
            hours,
        ));
    }
    let [d, unit, relation, quantity, units] = fields!(
        leg,
        r"(?:another )?([a-z0-9.-]+) (km|miles?) (in|at) ([a-z0-9.-]+) ([a-z/]+)"
    )?;
    let distance = measure(d)?;
    let unit = if unit == "km" { "km" } else { "miles" };
    let hours = if relation == "in" {
        elapsed(quantity, units)?
    } else if matches!(units, "mph" | "km/h") && distance_unit(units) == unit {
        format!("{distance} / {}", measure(quantity)?)
    } else {
        return None;
    };
    Some((unit, distance, hours))
}

// A room becomes free after cleanup. Half-open intervals put departures
// before arrivals at the same instant. Reject date changes and missing times.
fn room_count(facts: &str, query: &str) -> Option<i32> {
    if !matches!(
        query,
        "what is the fewest rooms needed"
            | "what is the minimum number of rooms needed"
            | "how many rooms are needed at minimum"
            | "how many rooms are required at minimum"
            | "how many rooms are needed"
            | "how many rooms are required"
    ) {
        return None;
    }
    let [buffer, count, spans] = fields!(
        facts,
        r"each (?:workshop|class|meeting|session|event) (?:needs|requires) (?:its own|a separate|one) room ",
        r"during the (?:session|event|meeting|class|workshop) and for ([a-z0-9-]+) minutes? of (?:cleanup|cleaning|turnaround) afterward\. ",
        r"(?:the )?([a-z0-9-]+) (?:sessions|classes|workshops|meetings|events) (?:run|are|are scheduled for) (.+)"
    )?;
    let cleanup = number(buffer)?;
    let count = positive(count)?;
    let mut events = Vec::new();
    let time = |s: &str| {
        let [hour, minute] = fields!(s, r"([01]?[0-9]|2[0-3]):([0-5][0-9])")?;
        Some(number(hour)? * 60 + number(minute)?)
    };
    for interval in spans
        .replace(", and ", ", ")
        .replace(" and ", ", ")
        .split(", ")
    {
        let (start, end) = interval
            .split_once('-')
            .or_else(|| interval.split_once(" to "))?;
        let (start, end) = (time(start)?, time(end)?);
        if start >= end || cleanup > 1440 {
            return None;
        }
        events.extend([(start, 1i32), (end + cleanup, -1)]);
    }
    if events.len() as u64 / 2 != count {
        return None;
    }
    events.sort_unstable();
    let (mut used, mut peak) = (0, 0);
    for (_, delta) in events {
        used += delta;
        peak = peak.max(used);
    }
    Some(peak)
}

// Restrict the sample space *before* counting favorable ordered pairs.
// Distinct means no replacement. The conditioning event and the target
// must identify one of the two named classes unambiguously.
fn conditional_pair(facts: &str, query: &str) -> Option<String> {
    let [items, na, a, nb, b, item, given] = fields!(
        facts,
        r"(?:i|you|we) (?:select|choose|draw|pick|take) (?:two|2) distinct ([a-z]+) uniformly at random ",
        r"from ([a-z0-9-]+) ([a-z]+) and ([a-z0-9-]+) ([a-z]+)[.;] ",
        r"given that at least one (?:selected |chosen |drawn )?([a-z]+) is (?:an? )?([a-z]+)"
    )?;
    if !same(items, item) || same(a, b) {
        return None;
    }
    let [event, category] = fields!(
        query,
        r"(?:what is|find|calculate) the probability (?:that )?(both are|exactly one is|neither is) (?:an? )?([a-z]+)"
    )?;
    let (yes, no) = match (same(given, a), same(given, b)) {
        (true, false) => (positive(na)?, positive(nb)?),
        (false, true) => (positive(nb)?, positive(na)?),
        _ => return None,
    };
    if !same(category, given) {
        return None;
    }
    let both = yes.checked_mul(yes - 1)?;
    let one = yes.checked_mul(no)?.checked_mul(2)?;
    let favorable = match event {
        "both are" => both,
        "exactly one is" => one,
        _ => 0,
    };
    Some(format!("{favorable} / {}", both.checked_add(one)?))
}

// Count equally likely ordered draws. Two draws require an explicit sampling
// rule because changing the pool after the first draw changes the denominator.
fn probability(facts: &str, query: &str) -> Option<String> {
    let (inventory, draw) = facts
        .split_once(". ")
        .or_else(|| facts.split_once("; "))
        .map_or((facts, None), |(a, b)| (a, Some(b)));
    let [contents, object] = fields!(
        inventory,
        r"(?:a|an|the) (?:bag|jar|box|urn|bowl|basket) (?:has|contains|holds) ",
        r"([a-z0-9, -]+) (balls?|marbles?|beads?|tokens?|chips?|cubes?|blocks?|stones?|socks?)"
    )?;
    let mut colors = std::collections::BTreeMap::new();
    let mut total = 0u64;
    let contents = contents.replace(", and ", ", ").replace(" and ", ", ");
    for entry in contents.split(", ") {
        let [count, color, item] = fields!(entry, r"([a-z0-9-]+) ([a-z]+)((?: [a-z]+)?)")?;
        let count = positive(count)?;
        let color = if color == "grey" { "gray" } else { color };
        if !matches!(
            color,
            "red"
                | "blue"
                | "green"
                | "yellow"
                | "orange"
                | "purple"
                | "pink"
                | "white"
                | "black"
                | "brown"
                | "gray"
                | "gold"
                | "silver"
        ) || (!item.is_empty() && !same(object, item.trim()))
            || colors.insert(color, count).is_some()
        {
            return None;
        }
        total = total.checked_add(count)?;
    }
    if colors.len() < 2 {
        return None;
    }
    let count = |color: &str| colors.get(color).copied();
    let query = query.replace("grey", "gray");
    let event = query
        .strip_prefix("what is the probability ")
        .or_else(|| query.strip_prefix("find the probability "))?;
    let (n, item, replacement, event, direct) = if let Some(draw) = draw {
        let [n, item, replacement] = fields!(
            draw,
            r"(?:if )?([a-z0-9]+) ([a-z]+) (?:is|are) (?:randomly )?(?:drawn|chosen|picked|selected|taken)",
            r"(?: at random)?(?: one (?:by one|at a time))?((?:,? (?:with|without) replacement)?)"
        ).or_else(|| fields!(
            draw,
            r"(?:if )?(?:i|you|we) (?:randomly )?(?:draw|choose|pick|select|take) ([a-z0-9]+) ([a-z]+)",
            r"(?: at random)?(?: one (?:by one|at a time))?((?:,? (?:with|without) replacement)?)"
        ))?;
        (
            n,
            item,
            replacement,
            event.strip_prefix("that ").unwrap_or(event),
            false,
        )
    } else {
        let [n, color, item, replacement] = fields!(
            event,
            r"of (?:randomly )?(?:drawing|choosing|picking|selecting) ([a-z0-9]+) ([a-z]+) ([a-z]+)",
            r"(?: at random)?((?:,? (?:with|without) replacement)?)"
        )?;
        (n, item, replacement, color, true)
    };
    let n = amount(n)?;
    if !same(item, object) {
        return None;
    }
    if n == 1 && replacement.is_empty() {
        let color = if direct {
            event
        } else if let Some(c) = event.strip_prefix("it is ") {
            c
        } else {
            let [item, color] = fields!(event, r"the ([a-z]+) is ([a-z]+)")?;
            if !same(item, object) {
                return None;
            }
            color
        };
        return Some(format!("{} / {total}", count(color)?));
    }
    if n != 2 || replacement.is_empty() {
        return None;
    }
    let remove = u64::from(replacement.contains("without"));
    let pairs = |k: u64| k.checked_mul(k.saturating_sub(remove));
    let all = pairs(total)?;
    if all == 0 {
        return None;
    }
    let favorable = if direct {
        pairs(count(event)?)?
    } else if let Some([qualifier, color]) = fields!(
        event,
        r"(at least one|exactly one|neither|only one) is ([a-z]+)"
    ) {
        let k = count(color)?;
        match qualifier {
            "at least one" => all.checked_sub(pairs(total - k)?)?,
            "neither" => pairs(total - k)?,
            _ => k.checked_mul(total - k)?.checked_mul(2)?,
        }
    } else if let Some([x, y]) = fields!(event, r"the first is ([a-z]+) and the second is ([a-z]+)")
    {
        if x == y {
            pairs(count(x)?)?
        } else {
            count(x)?.checked_mul(count(y)?)?
        }
    } else if let Some([x, y]) = fields!(event, r"one is ([a-z]+) and the other is ([a-z]+)") {
        if x == y {
            return None;
        }
        count(x)?.checked_mul(count(y)?)?.checked_mul(2)?
    } else {
        let [item, property] = fields!(
            event,
            r"(?:both|they|the two)((?: [a-z]+)?) are (?:both )?([a-z ]+)"
        )?;
        if !item.is_empty() && !same(item.trim(), object) {
            return None;
        }
        match property {
            "the same color" | "of the same color" | "different colors" | "of different colors" => {
                let equal = colors
                    .values()
                    .try_fold(0u64, |s, &k| s.checked_add(pairs(k)?))?;
                if property.contains("different") {
                    all.checked_sub(equal)?
                } else {
                    equal
                }
            }
            color => pairs(count(color)?)?,
        }
    };
    Some(format!("{favorable} / {all}"))
}

#[cfg(test)]
mod tests {
    use super::solve;

    #[test]
    fn compare_conditional_probability_with_enumeration() {
        for marked in 1..=6 {
            for plain in 1..=6 {
                let prefix = format!(
                    "I take two distinct tokens uniformly at random from {plain} squares and {marked} circles. Given that at least one token is a circle, what is the probability"
                );
                let mut counts = [0_u32; 3];
                for i in 0..marked + plain {
                    for j in i + 1..marked + plain {
                        counts[usize::from(i < marked) + usize::from(j < marked)] += 1;
                    }
                }
                let sample = counts[1] + counts[2];
                for (event, hits) in [
                    ("both are circles", counts[2]),
                    ("exactly one is a circle", counts[1]),
                    ("neither is a circle", 0),
                ] {
                    let task = format!("{prefix} {event}? Give a reduced fraction.");
                    let value = solve(&task).unwrap();
                    let (n, d) = value.split_once('/').unwrap();
                    assert_eq!(
                        n.parse::<u32>().unwrap() * sample,
                        hits * d.parse::<u32>().unwrap(),
                        "{task}"
                    );
                }
            }
        }
    }

    #[test]
    fn bind_totals_conditions_and_clock_boundaries() {
        for (task, value) in [
            ("Two vans travel in the same direction from the same origin. The first drives at 30 mph and the second leaves 30 minutes later at 40 mph. How many miles from the origin will the second catch up to the first?", "60"),
            ("A bus goes 10 miles at 10 mph, stops for 30 minutes, then returns via the same route at 20 mph. Find the average speed for the round-trip including the stop.", "10"),
            ("A bus goes 10 miles at 10 mph, stops for 30 minutes, then returns via the same route at 20 mph. Find the average speed for the round-trip excluding the stop. Fraction only.", "40/3"),
            ("A drone flies 6 km north, then 4000 m east and 3 km south. Calculate the magnitude of the displacement in meters.", "5000"),
            ("We choose two distinct cards uniformly at random from 4 aces and 2 kings. Given that at least one card is an ace, find the probability exactly one is an ace. Fraction only.", "4/7"),
            ("Each class needs a separate room during the class and for 15 minutes of cleaning afterward. Three classes are 11:00-11:45, 11:30-12:00 and 12:00-13:00. How many rooms are needed?", "2"),
            ("A printer prints 30 sheets in 1 minute while another prints 60 sheets in 3 minutes. The second works alone for 30 seconds then both work together on separate sheets. How many seconds will it take to print 60 sheets?", "90"),
            ("A printer prints 30 sheets in 1 minute while another prints 60 sheets in 3 minutes. The first works alone for 30 seconds then both work together on separate sheets. How many seconds will it take to print 10 sheets?", "20"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(value), "{task}");
        }
    }

    #[test]
    fn defer_unbound_or_irrational_queries() {
        for task in [
            "A drone flies 4 km south and 1 km west. Find the straight-line distance from the start in km.",
            "A drone flies 4 km south and 3 miles east. Find the straight-line distance to the start in miles.",
            "A bus goes 10 miles at 10 mph, stops for 30 minutes, then returns via the same route at 20 mph. Find the average speed for the round-trip.",
            "Two vans travel in the same direction from the same origin. The first drives at 40 mph and the second leaves 30 minutes later at 30 mph. How many miles from the origin will the second overtake the first?",
            "We choose two distinct cards uniformly at random from 4 aces and 2 kings. Given that at least one card is a queen, find the probability both are queens.",
            "Each class needs a separate room during the class and for 15 minutes of cleaning afterward. Three classes are 11:00-11:45 and 12:00-13:00. How many rooms are needed?",
            "A printer prints 30 sheets in 1 minute while another prints 60 labels in 3 minutes. The first works alone for 30 seconds then both work together on separate sheets. How many seconds will it take to print 10 sheets?",
        ] {
            assert_eq!(solve(task),None,"{task}");
        }
    }

    #[test]
    fn work_rates() {
        for (task, result) in [
            ("If 5 machines make 5 widgets in 5 minutes, how long would it take 100 machines to make 100 widgets?", "5"),
            ("Three printers can print 600 pages in 10 minutes. At the same rate, how many pages can 8 printers print in half an hour?", "4800"),
            ("Three printers can print 600 pages in 10 minutes. At the same rate, how many pages can 8 printers print in 0.5 hours? Give just the number.", "4800"),
            ("4 workers build 6 sheds in 9 days. How many workers are needed to build 8 sheds in 4 days?", "12"),
            ("If 3 bakers make 48 pies in 2 hours, how many minutes would 2 bakers need to make 12 pies?", "45"),
            ("6 workers can complete a job in 8 days. How many days will it take 4 workers to finish the same job?", "12"),
            ("Pipe A can fill a tank in 6 hours. Pipe B can fill it in 4 hours. How many hours will it take both pipes to fill the tank?", "2.4"),
            ("Ada can do a job in 6 days and Ben can do it in 12 days. Working together, how many days will they take to complete it?", "4"),
            ("A can finish a task in 4 hours. B can complete the same task in 6 hours. How long will it take them to finish the task together?", "2.4"),
            ("One pipe can fill a tank in 2 hours and another pipe in 40 minutes. How many minutes will it take them to fill the tank together?", "30"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(result), "{task}");
        }
    }

    #[test]
    fn travel_uses_total_time() {
        for (task, result) in [
            ("A train goes 30 mph for two hours and 60 mph for one hour. What is its average speed?", "40"),
            ("A car drives 120 km at 60 km/h and then another 120 km at 40 km/h. What is the average speed for the entire trip in km/h?", "48"),
            ("A cyclist rides 4 miles in 20 minutes and 3 miles in 10 minutes. What was the cyclist's average speed in mph?", "14"),
            ("A bus travels for 90 minutes at 40 km/h, then 20 km/h for 15 minutes. How many km does the bus travel in total? Integer only.", "65"),
            ("A van drives at 45 mph for an hour and at 20 mph for 45 minutes. What is the total distance traveled in miles?", "60"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(result), "{task}");
        }
    }

    #[test]
    fn drawing_with_and_without_replacement() {
        for (task, result) in [
            ("A jar has 3 red, 4 green, and 5 blue marbles. What is the probability of drawing a green marble? Give the reduced fraction only.", "1/3"),
            ("A bag contains 3 red and 2 blue balls. What is the probability of drawing two red balls with replacement? Give your answer as a fraction.", "9/25"),
            ("A bag contains 3 red and 2 blue balls. What is the probability of drawing two red balls without replacement? Answer as a decimal number.", "0.3"),
            ("A box contains 4 red blocks and 6 blue blocks. If you pick two blocks without replacement, what is the probability that both are blue? Answer with a simplified fraction.", "1/3"),
            ("An urn contains 5 black and 3 white balls. Two balls are drawn at random without replacement. What is the probability that at least one is white? Fraction only.", "9/14"),
            ("A bag holds 5 red, 2 green and 3 blue beads. Two beads are drawn with replacement. What is the probability the first is green and the second is red? Fraction in lowest terms.", "1/10"),
            ("A jar holds 2 red, 3 green and 5 blue balls. You draw 2 balls without replacement. What is the probability they are different colors? Fraction only.", "31/45"),
            ("A box has 2 blue balls and 1 grey ball. What is the probability of drawing a grey ball as a reduced fraction?", "1/3"),
            ("A bag has 1 red and 4 blue balls. Two balls are drawn without replacement. What is the probability one is red and the other is blue?", "0.4"),
            ("A bowl holds 1 red and 3 blue marbles. You pick two marbles without replacement. What is the probability that exactly one is blue?", "0.5"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(result), "{task}");
        }
    }

    #[test]
    fn reject_missing_assumptions_and_unbound_units() {
        for task in [
            "3 printers print 60 pages in 4 minutes. How many books can 5 printers print in 3 minutes?",
            "3 printers print 60 pages in 4 minutes. How many pages can 5 workers print in 3 minutes?",
            "3 printers print 60 pages in 4 minutes. How many pages can 5 printers print in 1 second?",
            "3 workers make 2 sheds in 2 days. How many workers are needed to make 1 shed in 2 days?",
            "6 workers can complete a job in 8 days. How many hours will it take 4 workers to finish the same job?",
            "3 printers print 60 pages in 4 minutes. How many pages can 5 printers print in 1 second? Fraction only.",
            "0 machines make 5 widgets in 5 minutes. How many widgets can 6 machines make in 5 minutes?",
            "A can do a job in 4 hours. A can do it in 6 hours. How long will it take them to do it together?",
            "A can do a job in 4 hours. B can do it in 6 hours. How long will it take them to do it together? Give the integer.",
            "One pipe can fill a tank in 4 hours and another pipe can empty it in 6 hours. How long will it take them to fill the tank together?",
            "A bus travels 30 km in 1 hour and 4 miles in 20 minutes. What is its average speed?",
            "A car travels at 30 mph for 2 hours, then 40 mph for 1 hour. How many km did it travel?",
            "A car travels at 30 mph for 2 hours, then 40 mph for 1 hour. How many miles did the truck travel?",
            "A car drives at 60 mph for 1 hour, then at 30 mph for 2 hours. What is its average speed? Show your work.",
            "A car drives 120 miles at 60 mph, then 30 miles at 0 mph. What is its average speed?",
            "A bag has 3 blue and 5 red balls. What is the probability of drawing two blue balls?",
            "A bag has 3 blue and 5 red balls. What is the probability of drawing a green ball?",
            "A bag has 3 blue and 5 blue balls. What is the probability of drawing a blue ball?",
            "A bag has 3 blue and 5 red balls. What is the probability of drawing a red marble?",
            "A bag has 3 blue balls and 5 red marbles. What is the probability of drawing a red marble?",
            "A bag has 18446744073709551615 blue and 5 red balls. What is the probability of drawing a red ball?",
            "A bag has 3 blue and 5 red balls. What is the probability of drawing a red ball? Output JSON.",
            "A bag has 2 blue and 1 red ball. What is the probability of drawing a red ball? Answer as a decimal.",
            "A bag has 2 blue and 1 red ball. What is the probability of drawing two red balls without replacement? Give a positive number.",
            "A bag has 3 blue and 5 red balls. What is the probability of drawing a red ball? Explain your answer. Fraction only.",
        ] {
            assert_eq!(solve(task), None, "{task}");
        }
    }
}
