//! Fixed-point inverse prices, weighted rates and metric geometry.
//! Distinct units and classes stay attached to their quantities.
use super::*;
use Answer::{Ratio, Whole};

pub(super) fn solve(facts: &[&str], ask: &str) -> Option<Answer> {
    let has = |word: &str| facts.iter().any(|s| s.contains(word));
    if ask.contains("saves ") {
        return plans(facts, ask);
    }
    if has("scale ") {
        return map_time(facts, ask);
    }
    if has(" layer ") {
        return capacity(facts, ask);
    }
    if has("per square ") {
        return border(facts, ask);
    }
    if has("one of ") && ask.contains("fraction") {
        return posterior(facts, ask);
    }
    if has(" gross ") {
        return expenses(facts, ask);
    }
    if has("%") {
        return subtotal(facts, ask);
    }
    if has(" per ") && has("$") {
        return blend(facts, ask);
    }
    if has(" per ") {
        return consumption(facts, ask);
    }
    sales(facts, ask)
}

fn cost(s: &str) -> Option<i128> {
    let x = fixed(s)?;
    (x % 10 == 0).then_some(x)
}

const PERCENT: i128 = 100 * SCALE;
fn percentage(s: &str) -> Option<i128> {
    fixed(s).filter(|&v| v <= PERCENT)
}

// x + y = quantity, px*x + py*y = value. Quantity and value are both
// expressed in the caller's unit, preserving the precision of fractional mass.
fn weighted_pair(quantity: i128, value: i128, px: i128, py: i128) -> Option<(i128, i128)> {
    let x = exact_div(value - quantity * py, px - py)?;
    (0..=quantity).contains(&x).then_some((x, quantity - x))
}

fn sales(facts: &[&str], ask: &str) -> Option<Answer> {
    let (opening, prices, exemptions, revenue) = if facts.len() == 4 {
        let [head, price, free, total] = bind(
            facts,
            [
                &[],
                &[" or "],
                &[" free"],
                &["sales ", "receipts ", "revenue "],
            ],
        )?;
        if head.contains(" sold ")
            || !price.contains("else") && !price.starts_with("the remaining ")
        {
            return None;
        }
        (head, price, Some(free), total)
    } else {
        let [head, price, total] = bind(
            facts,
            [&[], &[" or "], &["sales ", "receipts ", "revenue "]],
        )?;
        if price.contains("else") || price.starts_with("the remaining ") {
            return None;
        }
        (head, price, None, total)
    };
    let [total] = parse!(
        opening,
        r"(?:[a-z]+ ){1,6}(?:admits|admitted|has|had|sold|hosts|hosted|welcomed|welcomes) ([a-z0-9-]+) (?:people|guests|visitors|customers|attendees|spectators|tickets|passengers)"
    )?;
    let free = if let Some(info) = exemptions {
        let [n] = parse!(
            info,
            r"([a-z0-9-]+) [a-z]+ (?:get in|enter|ride|attend|entered|attended|got in) (?:for )?free"
        )?;
        uint(n)?
    } else {
        0
    };
    let [price1, a, kind, price2, b, other] = parse!(
        prices,
        r"(?:(?:everybody|everyone)(?: else)? (?:buys|bought)|(?:all|the remaining) [a-z]+ (?:buy|bought)) (?:either )?(?:an? )?",
        r"\$([0-9.]+) ([a-z]+) ([a-z]+) or (?:an? )?\$([0-9.]+) ([a-z]+) ([a-z]+)"
    )?;
    let [category, value] = parse!(
        revenue,
        r"((?:[a-z]+ )?)(?:sales|receipts|revenue) (?:total|totaled|were|was|are|is) \$([0-9.]+)"
    )?;
    let [label, unit] = parse!(
        ask,
        r"how many ([a-z]+) ([a-z]+) (?:were|are) (?:sold|purchased|bought)"
    )?;
    if !same(kind, other)
        || !same(kind, unit)
        || (!category.is_empty() && !same(category.trim(), kind))
        || same(a, b)
    {
        return None;
    }
    let (x, y) = weighted_pair(
        uint(total)? - free,
        cost(value)?,
        cost(price1)?,
        cost(price2)?,
    )?;
    if same(label, a) {
        Some(Whole(x))
    } else if same(label, b) {
        Some(Whole(y))
    } else {
        None
    }
}

fn mass_unit(name: &str) -> Option<&'static str> {
    match name {
        "kg" | "kilogram" | "kilograms" | "kilo" | "kilos" => Some("kg"),
        "g" | "gram" | "grams" => Some("g"),
        "lb" | "lbs" | "pound" | "pounds" => Some("lb"),
        "liter" | "liters" | "litre" | "litres" | "l" => Some("liter"),
        "gallon" | "gallons" => Some("gallon"),
        _ => None,
    }
}

fn blend(facts: &[&str], ask: &str) -> Option<Answer> {
    let [mixture, stock] = bind(facts, [&["average "], &["already "]])?;
    let [item, p, u, q, v, amount, w, price, z] = parse!(
        mixture,
        r"(?:[a-z]+ ){1,4}(?:blends?|mixes|mix|combines?) ([a-z]+) (?:costing|priced at|at) ",
        r"\$([0-9.]+) per ([a-z]+) and \$([0-9.]+) per ([a-z]+) to (?:make|produce|obtain) ([0-9.]+) ([a-z]+) ",
        r"(?:at|with) an average (?:cost|price) of \$([0-9.]+) per ([a-z]+)"
    )?;
    let [available, measure_unit, kind, label, other, remaining] = parse!(
        stock,
        r"(?:it|we|i|they|[a-z]+) already (?:has|have) ([0-9.]+) ([a-z]+) of (?:the )?(pricier|cheaper|more expensive|less expensive) ([a-z]+) ",
        r"and (?:plenty of|enough(?: of)?|an unlimited supply of) (?:the )?(pricier|cheaper|more expensive|less expensive) ([a-z]+)"
    )?;
    let [target, wanted, what] = parse!(
        ask,
        r"how many more ([a-z]+) of (?:the )?(pricier|cheaper|more expensive|less expensive) ([a-z]+) (?:does|do|will) [a-z]+ need"
    )?;
    let units = mass_unit(u)?;
    if [v, w, z, measure_unit, target]
        .iter()
        .any(|s| mass_unit(s) != Some(units))
        || [label, remaining, what].iter().any(|s| !same(s, item))
    {
        return None;
    }
    let high = |s: &str| matches!(s, "pricier" | "more expensive");
    if high(kind) != high(wanted) || high(kind) == high(other) {
        return None;
    }
    let (p, q, m) = (cost(p)?, cost(q)?, measure(amount)?);
    let (x, y) = weighted_pair(m, m * cost(price)?, p, q)?;
    let needed = if high(kind) == (p > q) { x } else { y };
    Some(Ratio((needed - fixed(available)?).max(0), SCALE))
}

// Remove fixed fees *before* reversing a percentage of the base.
fn subtotal(facts: &[&str], ask: &str) -> Option<Answer> {
    let [charges, total] = bind(facts, [&["%"], &[]])?;
    let [pct, kind, base, extra] = parse!(
        charges,
        r"(?:[a-z]+ ){1,4}(?:includes|contains|charges|adds) (?:an? )?([0-9.]+)% ",
        r"(service charge|tax|surcharge|tip|fee|discount) (?:on|off|of) (?:the )?([a-z ]*subtotal|[a-z ]*base price) ",
        r"(?:plus|and) (?:a )?(?:flat|fixed) \$([0-9.]+) (?:[a-z]+ )?(?:fee|charge)"
    )?;
    let [bill] = parse!(
        total,
        r"(?:the )?(?:final|total) (?:bill|cost|amount|price|charge) (?:is|was|comes to) \$([0-9.]+)(?: with no other charges)?"
    )?;
    let [count, part] = parse!(
        ask,
        r"for ([a-z0-9-]+) [a-z]+ (?:sharing|splitting|paying) equally,? (?:what is|find|calculate) the ([a-z ]+?) ",
        r"(?:per (?:person|guest|participant|customer)|each)(?: in dollars)?"
    )?;
    if part != base {
        return None;
    }
    let rate = percentage(pct)?;
    let factor = if kind == "discount" {
        PERCENT - rate
    } else {
        PERCENT + rate
    };
    Some(Ratio(
        (cost(bill)? - cost(extra)?) * PERCENT,
        factor * SCALE * positive(count)?,
    ))
}

fn expenses(facts: &[&str], ask: &str) -> Option<Answer> {
    let [sales, material, charges, kept] =
        bind(facts, [&[" sold "], &[" per "], &["%"], &[" after "]])?;
    let [n, item, price] = parse!(
        sales,
        r"(?:[a-z]+ ){1,5}sold ([a-z0-9-]+) ([a-z]+) (?:for|at) \$([0-9.]+) (?:each|apiece)"
    )?;
    let [cost_per, unit] = parse!(
        material,
        r"(?:[a-z]+ ){1,6}(?:costs?|came to|totaled) \$([0-9.]+) per ([a-z]+)"
    )?;
    let [percent, fee] = parse!(
        charges,
        r"(?:[a-z]+ ){1,4}(?:charged|took|charges|takes) ([0-9.]+)% of (?:gross sales|gross receipts|gross revenue) ",
        r"(?:plus|and) (?:a )?(?:fixed|flat) ([a-z ]*(?:fee|charge))"
    )?;
    let [net] = parse!(
        kept,
        r"(?:[a-z]+ ){1,3}(?:kept|retained|netted|earned) \$([0-9.]+) after (?:these|all|those) (?:costs|expenses|charges)"
    )?;
    let [target] = parse!(
        ask,
        r"(?:what was|what is|find|calculate) the ([a-z ]*(?:fee|charge))(?: in dollars)?"
    )?;
    if !same(item, unit) || target != fee {
        return None;
    }
    let units = positive(n)?;
    let income = units * cost(price)?;
    let fixed_costs = units * cost(cost_per)? + cost(net)?;
    Some(Ratio(
        income * (PERCENT - percentage(percent)?) - fixed_costs * PERCENT,
        SCALE * PERCENT,
    ))
}

fn plans(facts: &[&str], ask: &str) -> Option<Answer> {
    let [offer] = facts else { return None };
    let [x, y, u, a, m, n, v, b] = parse!(
        offer,
        r"(?:[a-z]+ ){1,5}(?:costs|is) \$([0-9.]+) (?:plus|and) \$([0-9.]+) per ([a-z]+) (?:under|with|for|on) (?:plan )?([a-z]+) ",
        r"and \$([0-9.]+) (?:plus|and) \$([0-9.]+) per ([a-z]+) (?:under|with|for|on) (?:plan )?([a-z]+)"
    )?;
    let [kind, unit, selected, amount, baseline] = parse!(
        ask,
        r"(?:what is|find|calculate) the (?:smallest|minimum|least) ((?:whole |positive |positive whole )?)number of ([a-z]+) (?:for|at) which ",
        r"(?:plan )?([a-z]+) saves at least \$([0-9.]+) (?:compared (?:with|to)|over|against) (?:plan )?([a-z]+)"
    )?;
    if a == b || !same(u, v) || !same(u, unit) {
        return None;
    }
    let (ax, ay, bx, by) = (cost(x)?, cost(y)?, cost(m)?, cost(n)?);
    let (start, gain) = if selected == b && baseline == a {
        (ax - bx, ay - by)
    } else if selected == a && baseline == b {
        (bx - ax, by - ay)
    } else {
        return None;
    };
    let minimum = i128::from(kind.starts_with("positive"));
    let delta = cost(amount)? - start;
    if minimum * gain >= delta {
        return Some(Whole(minimum));
    }
    if gain <= 0 {
        return None;
    }
    // Round up only when the question explicitly requires whole units.
    if !kind.contains("whole") && delta % gain != 0 {
        return None;
    }
    Some(Whole(ceiling(delta, gain)?))
}

// Convert integral millimetres from common metric lengths. Decline
// submillimetre dimensions rather than truncating at this representation.
fn millimeters(n: &str, u: &str) -> Option<i128> {
    let factor = match u {
        "m" | "meter" | "meters" | "metre" | "metres" => 1000,
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => 10,
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => 1,
        _ => return None,
    };
    exact_div(measure(n)? * factor, SCALE)
}

fn rectangle(s: &str) -> Option<(i128, i128)> {
    let [a, u, b, v] = parse!(s, r"([0-9.]+) ?([a-z]+) (?:by|x) ([0-9.]+) ?([a-z]+)")?;
    Some((millimeters(a, u)?, millimeters(b, v)?))
}

fn capacity(facts: &[&str], ask: &str) -> Option<Answer> {
    let [layer, pack, inventory] = bind(facts, [&[" layer "], &["each "], &[" have "]])?;
    let [depth, u, item, size] = parse!(
        layer,
        r"(?:we|i|you) (?:need|want|require) (?:a |an )?([0-9.]+) ?([a-z]+) (?:deep )?layer of ([a-z]+) (?:over|on|across) (?:a |an )?(.+?) ",
        r"(?:rectangle|rectangular [a-z]+)"
    )?;
    let [container, liters] = parse!(
        pack,
        r"each ([a-z]+) (?:supplies|contains|holds|provides|gives) ([0-9.]+) lit(?:ers?|res?)"
    )?;
    let [stored, material] = parse!(
        inventory,
        r"(?:we|i|you) (?:already )?have ([0-9.]+) lit(?:ers?|res?) of (?:loose |unused )?([a-z]+)"
    )?;
    let [label] = parse!(
        ask,
        r"(?:ignoring (?:compaction|waste|losses|spillage), )?how many (?:more |additional )?(?:whole )?([a-z]+) ",
        r"(?:must|should|do|will) (?:we|i|you) (?:buy|purchase|need)(?: at (?:a )?minimum)?"
    )?;
    if !same(container, label) || !same(material, item) {
        return None;
    }
    let (x, y) = rectangle(size)?;
    // 1 mL = 1000 cubic millimetres.
    let deficit = x * y * millimeters(depth, u)? - fixed(stored)? * 1000;
    Some(Whole(ceiling(deficit.max(0), measure(liters)? * 1000)?))
}

fn border(facts: &[&str], ask: &str) -> Option<Answer> {
    let [plot, frame, price] = bind(facts, [&[], &[" wide "], &["per square "]])?;
    let [area, size] = parse!(
        plot,
        r"(?:a |an |the )?rectangular ([a-z]+) (?:measures|is) (.+)"
    )?;
    let [kind, width, u, side, label] = parse!(
        frame,
        r"(?:a |an |the )?([a-z]+) ([0-9.]+) ?([a-z]+) wide (?:runs|lies|goes|extends) along all (?:four|4) sides ",
        r"(inside|outside) the ([a-z]+)(?:, leaving a rectangular [a-z]+ in the (?:center|centre|middle))?"
    )?;
    let [action, p, unit] = parse!(price, r"([a-z]+) costs? \$([0-9.]+) per square ([a-z]+)")?;
    let [work, target] = parse!(
        ask,
        r"how much (?:will|does) ([a-z]+) the (?:entire |whole )?([a-z]+) cost(?: in dollars)?"
    )?;
    if kind != target || action != work || label != area {
        return None;
    }
    let (a, b) = rectangle(size)?;
    let w = millimeters(width, u)? * 2;
    let covered = if side == "inside" {
        if w >= a.min(b) {
            return None;
        }
        a * b - (a - w) * (b - w)
    } else {
        (a + w) * (b + w) - a * b
    };
    Some(Ratio(
        covered * cost(p)?,
        millimeters("1", unit)?.pow(2) * SCALE,
    ))
}

// Fragments carry both the fuel unit and the road label so reversing the
// order of the road segments doesn't change which rate applies.
fn consumption(facts: &[&str], ask: &str) -> Option<Answer> {
    let [rates, trip] = bind(facts, [&[" per "], &[]])?;
    let [x, l, r, d, a, y, m, s, e, b] = parse!(
        rates,
        r"(?:[a-z]+ ){1,4}(?:uses|consumes|needs|burns) ([0-9.]+) ([a-z]+) per ([0-9.]+) ([a-z]+) (?:on|in) ([a-z]+) and ",
        r"([0-9.]+) ([a-z]+) per ([0-9.]+) ([a-z]+) (?:on|in) ([a-z]+)"
    )?;
    let [total, d1, first, d2, c, f] = parse!(
        trip,
        r"(?:a |the )?([0-9.]+) ([a-z]+) (?:trip|drive|route|journey) (?:includes|involves|has) ([0-9.]+) ([a-z]+) (?:in|on) ([a-z]+) ",
        r"and the (?:rest|remainder) (?:in|on) ([a-z]+)"
    )?;
    let [unit, reserve, other] = parse!(
        ask,
        r"how many ([a-z]+) (?:must|should|do) (?:i|we|you) start with to (?:arrive|finish) with (?:exactly )?([0-9.]+) ",
        r"([a-z]+) (?:left|remaining)(?: without refuel(?:l)?ing)?"
    )?;
    let fuel = mass_unit(l)?;
    if a == b
        || !matches!(fuel, "liter" | "gallon")
        || [m, unit, other].iter().any(|v| mass_unit(v) != Some(fuel))
        || !matches!(d, "km" | "miles" | "mile")
        || [e, d1, d2].iter().any(|v| !same(v, d))
    {
        return None;
    }
    let (first, total) = (fixed(first)?, measure(total)?);
    if first > total {
        return None;
    }
    let (first, second) = if c == a && f == b {
        (first, total - first)
    } else if c == b && f == a {
        (total - first, first)
    } else {
        return None;
    };
    let (r, s) = (measure(r)?, measure(s)?);
    Some(Ratio(
        measure(x)? * first * s + measure(y)? * second * r + fixed(reserve)? * r * s,
        SCALE * r * s,
    ))
}

fn map_time(facts: &[&str], ask: &str) -> Option<Answer> {
    let [map, travel] = bind(facts, [&["scale "], &["km/h"]])?;
    let [scale, length, u] = parse!(
        map,
        r"(?:on a |on the )?map (?:at|with) (?:a )?scale (?:of )?1:([0-9]+(?:,[0-9]{3})*),? (?:[a-z]+ ){1,4}(?:is|measures) ([0-9.]+) ?([a-z]+)(?: long)?"
    )?;
    let [part, v, w] = parse!(
        travel,
        r"(?:i|we|they|you) (?:travel|walk|run|cycle|drive|ride) the first ([a-z]+|[0-9]+/[0-9]+) of the (?:distance|route|trip|way) ",
        r"at ([0-9.]+) km/h and the (?:remainder|rest|balance) at ([0-9.]+) km/h"
    )?;
    let [requested] = parse!(
        ask,
        r"(?:with no stops,? |without (?:stops|stopping),? )?how many (minutes|hours) does the (?:full |whole |entire )?[a-z]+ take"
    )?;
    let (a, b) = match part {
        "half" => (1, 2),
        "third" => (1, 3),
        "quarter" | "fourth" => (1, 4),
        "fifth" => (1, 5),
        _ => {
            let (x, y) = part.split_once('/')?;
            (positive(x)?, positive(y)?)
        }
    };
    if a >= b || scale.split(',').skip(1).any(|part| part.len() != 3) {
        return None;
    }
    let distance = millimeters(length, u)? * positive(&scale.replace(',', ""))?;
    let (x, y) = (measure(v)?, measure(w)?);
    let factor = if requested == "minutes" { 60 } else { 1 };
    Some(Ratio(
        distance * factor * (a * y + (b - a) * x),
        1000 * b * x * y,
    ))
}

// P(source | event) = contribution(source) / total event mass. Check
// complementary shares instead of assuming the second branch is the rest.
fn posterior(facts: &[&str], ask: &str) -> Option<Answer> {
    let [partition, one, two] = bind(
        facts,
        [&["exactly one of "], &[" it handles"], &["% of its "]],
    )?;
    let [item] = parse!(
        partition,
        r"each ([a-z]+) (?:passes through|goes through|is handled by|is routed through|is assigned to) exactly one of (?:two|2) [a-z]+"
    )?;
    let [a, portion, units, event, p, sample] = parse!(
        one,
        r"([a-z]+) handles ([0-9.]+)% of ([a-z]+) and ([a-z]+) ([0-9.]+)% of (?:the )?([a-z]+) it handles"
    )?;
    let [b, remainder, event2, q, group] = parse!(
        two,
        r"([a-z]+) handles (the rest|the remainder|[0-9.]+% of [a-z]+) and ([a-z]+) ([0-9.]+)% of its (?:own )?([a-z]+)"
    )?;
    let [condition, category, which] = parse!(
        ask,
        r"what fraction of (?:all )?([a-z]+) ([a-z]+) (?:went through|passed through|were handled by|were routed through|were assigned to) ([a-z]+)"
    )?;
    if a == b
        || [units, sample, group, category]
            .iter()
            .any(|v| !same(item, v))
        || event != event2
    {
        return None;
    }
    let action = event.strip_suffix('s')?;
    if condition.strip_suffix("ed") != Some(action)
        && !(action.ends_with('e') && condition.strip_suffix('d') == Some(action))
    {
        return None;
    }
    let share = percentage(portion)?;
    if let Some((n, name)) = remainder.split_once("% of ") {
        if !same(name, item) || percentage(n)? + share != PERCENT {
            return None;
        }
    }
    let x = share * percentage(p)?;
    let y = (PERCENT - share) * percentage(q)?;
    let value = if which == a {
        x
    } else if which == b {
        y
    } else {
        return None;
    };
    Some(Ratio(value, x + y))
}
