//! Compound data operations such as summing differences, sorting net
//! balances, matching capacity and projecting weighted rankings.
use super::{
    calendar::{month, weekday},
    cents, count, identifier, number_only, price, sentences, words, BTreeMap, BTreeSet, Cheapest,
    Sheet,
};

fn same_noun(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    fn plural(noun: &str) -> String {
        if ["ch", "sh", "s", "x", "z"]
            .iter()
            .any(|end| noun.ends_with(end))
        {
            return format!("{noun}es");
        }
        if let Some(root) = noun.strip_suffix('y') {
            if !root.ends_with(['a', 'e', 'i', 'o', 'u']) {
                return format!("{root}ies");
            }
        }
        format!("{noun}s")
    }
    a == b || plural(&a) == b || plural(&b) == a
}

pub(super) fn sum_difference(head: &str, sheet: Sheet) -> Option<String> {
    let clauses = sentences(head);
    let [request, rule, format] = clauses.as_slice() else {
        return None;
    };
    if !number_only(format) {
        return None;
    }
    let q = grammar!(
        r"how many ([a-z-]+) (?:do (?:we|i) (?:still )?need to ",
        r"(?:pack|ship|fill|send|deliver)|are (?:still )?(?:needed|remaining|left)) for ",
        r"(?:the )?([a-z0-9 -]+?)(?: pickup| shipment| delivery| site)?"
    )
    .captures(request)?;
    let filter = grammar!(
        r"(?:for each|for every) ([a-z_-]+) ([a-z_-]+)(?: there)?, subtract ([a-z_]+) from ",
        r"([a-z_]+) and (?:add up|sum|total) (?:the )?(?:remaining )?([a-z-]+)"
    )
    .captures(rule)?;
    if !same_noun(&filter[5], &q[1]) || !words(&q[2]) || filter[3].eq_ignore_ascii_case(&filter[4])
    {
        return None;
    }
    let status = sheet.column(&["status", "state"])?;
    let location = sheet.column(&["site", "location", "destination", "branch", "place"])?;
    let minus = sheet.column(&[&filter[3]])?;
    let plus = sheet.column(&[&filter[4]])?;
    if !sheet
        .headers
        .iter()
        .any(|h| same_noun(h, &filter[2]) || h == "id")
    {
        return None;
    }
    let mut matched = false;
    let mut total = 0u64;
    for row in sheet.rows {
        let amount = count(&row[plus])?.checked_sub(count(&row[minus])?)?;
        let name = row[location].split(',').next()?.trim();
        if name.eq_ignore_ascii_case(&q[2]) && row[status].eq_ignore_ascii_case(&filter[1]) {
            matched = true;
            total = total.checked_add(amount.into())?;
        }
    }
    matched.then(|| total.to_string())
}

pub(super) fn balances(head: &str, sheet: Sheet) -> Option<String> {
    let clauses = sentences(head);
    let [today, rule, format] = clauses.as_slice() else {
        return None;
    };
    let t = grammar!(
        r"(?:(?:i'm|we're|i am|we are) (?:chasing|reviewing|checking) (?:late |overdue ",
        r"|outstanding )?(?:payments|bills|invoices) on|today is|as of) ([a-z]+) (\d\d?)"
    )
    .captures(today)?;
    let filter = grammar!(
        r"(?:include|select|keep|show) (?:only )?(?:the )?(?:invoices|bills|orders) due ",
        r"(before|on or before) today with (?:money still owed|a positive balance|unpaid ",
        r"balance|money owed|outstanding balances?)"
    )
    .captures(rule)?;
    let order = grammar!(
        r"(?:list|return|give|sort|output) (?:their |the )?ids (?:from )?(largest to ",
        r"smallest|smallest to largest|highest to lowest|lowest to highest) (?:unpaid ",
        r"|outstanding )?balance,? as a json array(?: of strings)?"
    )
    .captures(format)?;
    let key = sheet.key(&["id", "invoice id", "bill id"])?;
    let issued = sheet.column(&["billed", "invoiced", "amount", "total", "bill"])?;
    let paid = sheet.column(&["paid", "received", "payments"])?;
    let day = sheet.headers.iter().position(|h| {
        h.strip_suffix(" due date")
            .or_else(|| h.strip_suffix(" due day"))
            .is_some_and(|m| month(m).is_some() && month(m) == month(&t[1]))
    })?;
    if sheet.headers.iter().filter(|h| h.contains("due")).count() != 1 {
        return None;
    }
    let max_day = match month(&t[1])? {
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let valid = |s: &str| count(s).filter(|n| (1..=max_day).contains(n));
    let now = valid(&t[2])?;
    let inclusive = filter[1].eq_ignore_ascii_case("on or before");
    let mut balances = BTreeMap::new();
    for row in sheet.rows {
        let due = valid(&row[day])?;
        let balance = cents(&row[issued])?.checked_sub(cents(&row[paid])?)?;
        if (due < now || inclusive && due == now)
            && balance > 0
            && balances.insert(balance, row[key].clone()).is_some()
        {
            return None;
        }
    }
    let mut ids = balances.into_values().collect::<Vec<_>>();
    if matches!(
        order[1].to_ascii_lowercase().as_str(),
        "largest to smallest" | "highest to lowest"
    ) {
        ids.reverse();
    }
    serde_json::to_string(&ids).ok()
}

pub(super) fn quotes(head: &str, sheet: Sheet) -> Option<String> {
    let clauses = sentences(head);
    let [request, rule, output] = clauses.as_slice() else {
        return None;
    };
    let q = grammar!(
        r"(?:choose|find|select|pick) (?:the )?(?:cheapest|lowest cost) ",
        r"(?:quote|offer|vendor|supplier) (?:that can deliver|for) ([a-z0-9-]+) ([a-z-]+) ",
        r"(by|before) ([a-z]+)"
    )
    .captures(request)?;
    let r = grammar!(
        r"(?:each (?:quote|offer|supplier|vendor) (?:charges|includes)|allow|include|add) ",
        r"(?:one|a single|a|the) (?:flat )?(?:delivery |shipping |fixed )?fee (?:plus|and) ",
        r"(?:a |the )?(?:rate|cost|price) per ([a-z-]+)"
    )
    .captures(rule)?;
    if !same_noun(&q[2], &r[1])
        || !grammar!(
            r"(?:return|give|output|list|reply)(?: just| only)? (?:with )?(?:(?:the ",
            r")?(?:supplier|vendor|name) and total (?:in the format |as ))?name ",
            r"\$(?:\d+|total|amount)"
        )
        .is_match(output)
    {
        return None;
    }
    let quantity = count(&q[1])?;
    if quantity == 0 {
        return None;
    }
    let deadline = weekday(&q[4])?;
    let inclusive = q[3].eq_ignore_ascii_case("by");
    let key = sheet.key(&["supplier", "vendor", "name"])?;
    let delivery = sheet.column(&[
        "earliest delivery",
        "delivery",
        "delivery day",
        "earliest day",
    ])?;
    let unit = sheet.column(&[
        &format!("per {}", &r[1]),
        "unit cost",
        "unit price",
        "rate",
        "price per unit",
    ])?;
    let fee = sheet.column(&[
        "fee",
        "shipping",
        "delivery fee",
        "fixed fee",
        "shipping fee",
    ])?;
    let mut best = Cheapest::default();
    for row in sheet.rows {
        let date = weekday(&row[delivery])?;
        let amount = cents(&row[unit])?
            .checked_mul(quantity.into())?
            .checked_add(cents(&row[fee])?)?;
        if date < deadline || inclusive && date == deadline {
            best.offer(amount, &row[key]);
        }
    }
    let (value, name) = best.unique()?;
    Some(format!("{name} {}", price(value)))
}

pub(super) fn inventory(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [request, schema, filter] = clauses.as_slice() else {
        return None;
    };
    let q = grammar!(
        r"(?:from (?:this |the )?(?:[a-z-]+ )?(?:export|data|inventory), ",
        r")?(?:return|give|produce|output)(?: just| only)? (?:a )?json object mapping (?:each ",
        r")?(?:[a-z-]+ )?(?:id|code|sku|key) to (?:the )?(?:number|sum|total) of (?:usable ",
        r"|available |eligible )?([a-z_]+) (?:at|in) ([a-z0-9_-]+)"
    )
    .captures(request)?;
    let s = grammar!(r"each ([a-z-]+) is \[([a-z_ ,]+)\]").captures(schema)?;
    let f = grammar!(
        r"(?:exclude|skip|ignore) ([a-z_]+) ([a-z-]+) and (include|exclude|omit) [a-z-]+ with ",
        r"zero (?:usable |available |eligible )?([a-z_]+)"
    )
    .captures(filter)?;
    if !same_noun(&s[1], &f[2]) || !same_noun(&q[1], &f[4]) {
        return None;
    }
    let headers = s[2]
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .collect::<Vec<_>>();
    if headers.len() != 3 || headers.iter().collect::<BTreeSet<_>>().len() != 3 {
        return None;
    }
    let site = headers.iter().position(|h| {
        matches!(
            h.as_str(),
            "site" | "location" | "warehouse" | "bin" | "store" | "branch"
        )
    })?;
    let units = headers.iter().position(|h| h.eq_ignore_ascii_case(&q[1]))?;
    let held = headers.iter().position(|h| h.eq_ignore_ascii_case(&f[1]))?;
    if [site, units, held]
        .into_iter()
        .collect::<BTreeSet<_>>()
        .len()
        != 3
    {
        return None;
    }
    let records: serde_json::Value = serde_json::from_str(data).ok()?;
    let records = records.as_object()?;
    // Keys and location codes never contain colons. A mismatch therefore
    // includes duplicate object members (otherwise overwritten by serde).
    if data.matches(':').count() != records.len() || records.is_empty() {
        return None;
    }
    let mut result = BTreeMap::new();
    for (id, lots) in records {
        if !identifier(id) {
            return None;
        }
        let mut tally = 0u64;
        for lot in lots.as_array()? {
            let lot = lot.as_array()?;
            if lot.len() != 3 {
                return None;
            }
            let amount = lot[units].as_u64()?;
            let reserved = lot[held].as_bool()?;
            let location = lot[site].as_str()?;
            if !identifier(location) {
                return None;
            }
            if location == &q[2] && !reserved {
                tally = tally.checked_add(amount)?;
            }
        }
        if tally != 0 || f[3].eq_ignore_ascii_case("include") {
            result.insert(id, tally);
        }
    }
    serde_json::to_string(&result).ok()
}

fn size_order(order: &str) -> Option<Vec<&str>> {
    let sizes = order.split(',').map(str::trim).collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    if sizes.len() < 2
        || sizes.len() > 64
        || !sizes
            .iter()
            .all(|s| identifier(s) && seen.insert(s.to_ascii_lowercase()))
    {
        return None;
    }
    Some(sizes)
}

pub(super) fn group_sizes(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [intro @ .., operation, layout, format] = clauses.as_slice() else {
        return None;
    };
    if intro.len() > 1
        || intro.first().is_some_and(|i| {
            !grammar!(
                r"(?:clean up|prepare|format) (?:this|the) (?:[a-z-]+ )?list(?: for (?:the |our ",
                r")?[a-z -]+)?"
            )
            .is_match(i)
        })
    {
        return None;
    }
    let op = grammar!(
        r"(?:combine|sum|group|merge) (?:entries|rows|items) (?:with the same size|by size), ",
        r"(?:remove|omit|drop|exclude) (?:sizes whose (?:combined )?(?:quantity|total) is ",
        r"zero|zero totals),? and (?:list|sort|output) (?:the rest )?in size order (?:of ",
        r")?([a-z0-9, _-]+)"
    )
    .captures(operation)?;
    let style = grammar!(
        r"(?:use|leave) (?:one|a single) space between entries, (?:each )?(?:written ",
        r"|formatted )?as (quantity|size) followed immediately by (size|quantity)"
    )
    .captures(layout)?;
    if style[1].eq_ignore_ascii_case(&style[2])
        || !grammar!(
            r"(?:return|output|give|reply)(?: just| only)? (?:with )?(?:the |a ",
            r")?(?:line|result|single line)"
        )
        .is_match(format)
    {
        return None;
    }
    let sizes = size_order(&op[1])?;
    let mut totals = vec![0i64; sizes.len()];
    for line in data.lines() {
        let mut fields = line.split_ascii_whitespace();
        let key = fields.next()?;
        let i = sizes.iter().position(|s| *s == key)?;
        totals[i] = totals[i].checked_add(fields.next()?.parse().ok()?)?;
        if fields.next().is_some() {
            return None;
        }
    }
    let left = style[1].eq_ignore_ascii_case("quantity");
    let result = sizes
        .into_iter()
        .zip(totals)
        .filter(|(_, n)| *n != 0)
        .map(|(size, n)| {
            if left {
                format!("{n}{size}")
            } else {
                format!("{size}{n}")
            }
        })
        .collect::<Vec<_>>();
    Some(result.join(" "))
}

fn objects<'a>(
    line: &'a str,
    kind: &str,
    sizes: &[&str],
    resources: bool,
) -> Option<Vec<(&'a str, usize)>> {
    let (category, mut remaining) = line.split_once(':')?;
    if !same_noun(category.trim(), kind) {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut items = vec![];
    loop {
        let (entry, tail) = remaining.trim().split_once(')')?;
        let (id, spec) = entry.split_once('(')?;
        let id = id.trim();
        if !identifier(id) || !seen.insert(id.to_ascii_lowercase()) {
            return None;
        }
        let (size, available) = if resources {
            let (size, state) = spec.split_once(',')?;
            (
                size,
                match state.trim().to_ascii_lowercase().as_str() {
                    "free" | "available" => true,
                    "taken" | "occupied" | "busy" => false,
                    _ => return None,
                },
            )
        } else {
            (spec, true)
        };
        let rank = sizes.iter().position(|r| *r == size.trim())?;
        if available {
            items.push((id, rank));
        }
        if tail.trim().is_empty() {
            break;
        }
        remaining = tail.trim_start().strip_prefix(',')?;
    }
    Some(items)
}

pub(super) fn allocate(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [intro @ .., assign, unique, order, output] = clauses.as_slice() else {
        return None;
    };
    if intro.len() > 1
        || intro.first().is_some_and(|i| {
            !grammar!(r"(?:i'm|i am|we are) (?:assigning|allocating|matching) [a-z -]+").is_match(i)
        })
    {
        return None;
    }
    let job = grammar!(
        r"(?:match|assign|allocate) each (?:waiting )?([a-z-]+) (?:to|into) the smallest ",
        r"(?:free|available) ([a-z-]+) large enough(?: for it)?, (?:processing |taking ",
        r")?([a-z-]+) in (?:the )?order (?:listed|given)"
    )
    .captures(assign)?;
    let limit = grammar!(r"(?:use|assign) each ([a-z-]+) (?:only )?once").captures(unique)?;
    let sizes = grammar!(r"size order(?: is|:) ([a-z0-9 ,_-]+)").captures(order)?;
    let output = grammar!(
        r"(?:give|return|output)(?: only| just)? (?:a )?json object mapping ([a-z-]+) ids to ",
        r"([a-z-]+) ids"
    )
    .captures(output)?;
    if !same_noun(&job[1], &job[3])
        || !same_noun(&job[1], &output[1])
        || !same_noun(&job[2], &limit[1])
        || !same_noun(&job[2], &output[2])
    {
        return None;
    }
    let ranks = size_order(&sizes[1])?;
    let mut rows = data.lines();
    let requests = objects(rows.next()?, &job[1], &ranks, false)?;
    let mut free = objects(rows.next()?, &job[2], &ranks, true)?;
    if rows.next().is_some() {
        return None;
    }
    let mut result = BTreeMap::new();
    for (id, rank) in requests {
        let best = free
            .iter()
            .filter(|(_, capacity)| *capacity >= rank)
            .map(|(_, capacity)| *capacity)
            .min()?;
        let mut choices = free
            .iter()
            .enumerate()
            .filter(|(_, (_, capacity))| *capacity == best);
        let chosen = choices.next()?.0;
        if choices.next().is_some() {
            return None;
        }
        result.insert(id, free.remove(chosen).0);
    }
    serde_json::to_string(&result).ok()
}

pub(super) fn ballot(head: &str, data: &str) -> Option<String> {
    let clauses = sentences(head);
    let [changes, weight, rule, spec] = clauses.as_slice() else {
        return None;
    };
    let withdrawal = grammar!(
        r"(?:[a-z -]+ )?(?:dropped|removed|drop|remove|exclude) ([a-z0-9 ',-]+?) from (?:the ",
        r")?(?:ballot|list|election)(?: because [a-z '-]+)?"
    )
    .captures(changes)?;
    if !grammar!(
        r"each row (?:shows|gives|lists) (?:how many [a-z]+ submitted that ranking|(?:the ",
        r")?number of (?:votes|voters)), (?:favorite|best|highest) first"
    )
    .is_match(weight)
        || !grammar!(
            r"(?:give|assign|award) each (?:[a-z]+'s )?vote to the first [a-z-]+ still ",
            r"(?:available|eligible)(?: in their row)?"
        )
        .is_match(rule)
        || !grammar!(
            r"(?:return|give|list|output)(?: just| only)? (?:the )?winner and (?:its |their ",
            r")?vote count,? separated by (?:one|a single) space"
        )
        .is_match(spec)
    {
        return None;
    }
    let withdrawn = withdrawal[1]
        .split(',')
        .map(str::trim)
        .collect::<BTreeSet<_>>();
    if !withdrawn.iter().all(|s| words(s)) {
        return None;
    }
    let mut tally = BTreeMap::<&str, i64>::new();
    let mut seen = BTreeSet::new();
    for row in data.lines() {
        let (n, ranking) = row.split_once('|')?;
        let n = count(n.trim())?;
        if n == 0 {
            return None;
        }
        let mut names = BTreeSet::new();
        let mut selected = None;
        for candidate in ranking.split('>').map(str::trim) {
            if !words(candidate) || !names.insert(candidate) {
                return None;
            }
            seen.insert(candidate);
            if selected.is_none() && !withdrawn.contains(candidate) {
                selected = Some(candidate);
            }
        }
        if let Some(choice) = selected {
            *tally.entry(choice).or_default() += i64::from(n);
        }
    }
    if !withdrawn.is_subset(&seen) {
        return None;
    }
    let mut best = Cheapest::default();
    for (winner, total) in tally {
        best.offer(-total, winner);
    }
    let (negative, name) = best.unique()?;
    Some(format!("{name} {}", -negative))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{check, decline};

    #[test]
    fn columns_bind_by_name_and_location_boundary() {
        let task="How many bikes are left for North? For every active job, subtract shipped from requested and sum the remaining bikes. Output total only.\nstate,job,requested,shipped,branch\nactive,C,25,7,\"North, Unit 1\"\nactive,B,16,3,Northwest\nactive,A,8,2,North\nhold,D,6,0,North";
        check(task, "24");
        check(&task.replace("for North?", "for Northwest?"), "13");
        decline(&task.replace("remaining bikes", "remaining carts"));
        decline(&task.replace("shipped,branch", "shipped,state"));
        decline(&task.replace("8,2", "8,20"));
    }

    #[test]
    fn deadline_is_applied_before_sorting_net_payments() {
        let task="Today is April 9. Show bills due on or before today with a positive balance. Return IDs smallest to largest outstanding balance as a JSON array.\nid,paid,total,Apr due date\n0005,7.50,8,8\nK,1,2,9\nP,6,6,2\nF,3,140,10";
        check(task, r#"["0005","K"]"#);
        check(&task.replace("on or before", "before"), r#"["0005"]"#);
        decline(&task.replace("7.50", "7.00"));
        decline(&task.replace("Apr due date", "Jan due date"));
        decline(&task.replace("140,10", "140,31"));
    }

    #[test]
    fn fixed_plus_variable_cost_switches_vendor_at_the_crossover() {
        for n in 1..=48 {
            let request=format!("Find the cheapest offer for {n} toys before Thursday. Include a shipping fee and the cost per toy. Return Name $amount.\nVendor | Fee | unit price | delivery\nLark | 6 | $2 | Mon\nBrook | 0 | $3 | Wed\nNoon | 0 | $1 | Thu");
            let a = 6 + 2 * n;
            let b = 3 * n;
            if a == b {
                decline(&request)
            } else if a < b {
                check(&request, &format!("Lark ${a}"))
            } else {
                check(&request, &format!("Brook ${b}"))
            }
            check(
                &request.replace("before Thursday", "by Thursday"),
                &format!("Noon ${n}"),
            );
        }
        check("Select the lowest cost supplier for 3 cups by Wednesday. Add one fixed fee plus a price per cup. Give Name $total.\nName,per cup,fee,delivery\nA,$1.13,$1.99,Tue\nB,$2,$0,Wed", "A $5.38");
    }

    #[test]
    fn named_json_columns_and_explicit_zero_policy() {
        let task = r#"Produce a JSON object mapping SKU to sum of eligible cases in East. Each batch is [damaged, cases, branch]. Skip damaged batches and include products with zero cases.
{"L":[[true,20,"East"],[false,7,"East"],[false,6,"West"]],"P":[],"Q":[[false,4,"West"]]}"#;
        check(task, r#"{"L":7,"P":0,"Q":0}"#);
        check(
            &task
                .replace("include products", "omit products")
                .replace("in East", "in West"),
            r#"{"L":6,"Q":4}"#,
        );
        decline(&task.replace("damaged, cases", "cases, damaged"));
        decline(&task.replace("false,4", "false,-4"));
        decline(&task.replace("\"P\":[]", "\"L\":[]"));
    }

    #[test]
    fn signed_counts_reduce_in_declared_order() {
        let task="Merge rows by size, drop zero totals and output in size order long, short, regular. Use a single space between entries, as size followed immediately by quantity. Return the line.\nregular 6\nlong 2\nshort 2\nlong -1\nshort -2";
        check(task, "long1 regular6");
        check(
            &task.replace(
                "size followed immediately by quantity",
                "quantity followed immediately by size",
            ),
            "1long 6regular",
        );
        decline(&task.replace("regular 6", "extra 6"));
        decline(&task.replace("long, short", "long, long"));
    }

    #[test]
    fn rank_first_eligible_and_reject_ties() {
        let task="Remove Aria from the election. Each row gives the number of voters, best first. Assign each vote to the first candidate still eligible. List the winner and vote count separated by a single space.\n3 | Tia > Jel > Aria\n5 | Aria > Jel > Tia\n1 | Jel > Tia";
        check(task, "Jel 6");
        check(&task.replace("Remove Aria", "Remove Jel"), "Aria 5");
        decline(&task.replace("3 |", "6 |"));
        decline(&task.replace("3 | Tia", "3 | Jel"));
    }

    #[test]
    fn smallest_feasible_distinct_resources_in_input_order() {
        let task="Assign each group to the smallest free hall large enough, taking groups in the order given. Use each hall only once. Size order is tiny, small, large. Give a JSON object mapping group IDs to hall IDs.\nGroups: B (tiny), A (small)\nHalls: S (small, available), T (tiny, occupied), L (large, free)";
        check(task, r#"{"A":"L","B":"S"}"#);
        check(&task.replace("occupied", "free"), r#"{"A":"S","B":"T"}"#);
        decline(&task.replace("T (tiny, occupied)", "T (small, available)"));
        decline(&task.replace("A (small)", "B (small)"));
        decline(&task.replace("L (large, free)", "L (large, taken)"));
    }
}
