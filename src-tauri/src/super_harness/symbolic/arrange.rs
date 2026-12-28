//! Small finite-domain assignment solver. Variables are people, events,
//! symbols or categories. Each all-different group maps onto the same slots.
//! Keep an answer only when every satisfying solution agrees on the query.
use super::{count, names, position};

struct Puzzle<'a> {
    n: usize,
    labels: Vec<&'a str>,
    domains: Vec<u16>,
    constraints: Vec<Vec<(usize, Vec<u16>)>>,
}

fn bits(mask: u16) -> impl Iterator<Item = usize> {
    (0..16).filter(move |&i| mask & (1 << i) != 0)
}

impl<'a> Puzzle<'a> {
    fn new(n: usize, groups: usize) -> Option<Self> {
        if !(2..=10).contains(&n) || groups > 2 {
            return None;
        }
        let mut p = Self {
            n,
            labels: vec![],
            domains: vec![(1 << n) - 1; n * groups],
            constraints: vec![vec![]; n * groups],
        };
        for group in 0..groups {
            for i in 0..n {
                for j in 0..i {
                    p.rel(group * n + i, group * n + j, |a, b| a != b)?;
                }
            }
        }
        Some(p)
    }
    fn register(&mut self, name: &'a str) -> Option<usize> {
        if let Some(i) = position(&self.labels, name) {
            return Some(i);
        }
        if self.labels.len() >= self.domains.len() || !(1..=24).contains(&name.len()) {
            return None;
        }
        self.labels.push(name);
        Some(self.labels.len() - 1)
    }
    fn fix(&mut self, i: usize, allowed: impl Fn(usize) -> bool) -> Option<()> {
        let mask = self.domains.get_mut(i)?;
        for a in bits(*mask) {
            if !allowed(a) {
                *mask &= !(1 << a);
            }
        }
        (*mask != 0).then_some(())
    }
    fn rel(&mut self, i: usize, j: usize, allowed: impl Fn(usize, usize) -> bool) -> Option<()> {
        if i == j || i >= self.domains.len() || j >= self.domains.len() {
            return None;
        }
        let mut f = vec![0; self.n];
        let mut g = vec![0; self.n];
        for (x, row) in f.iter_mut().enumerate() {
            for (y, col) in g.iter_mut().enumerate() {
                if allowed(x, y) {
                    *row |= 1 << y;
                    *col |= 1 << x;
                }
            }
        }
        self.constraints[i].push((j, f));
        self.constraints[j].push((i, g));
        Some(())
    }
    fn solve(&self, project: impl Fn(&[usize]) -> String) -> Option<String> {
        if self.labels.len() != self.domains.len() {
            return None;
        }
        let mut answer = None;
        let mut budget = 60_000;
        self.branch(self.domains.clone(), &mut budget, &project, &mut answer)?;
        answer
    }
    fn branch(
        &self,
        mut slots: Vec<u16>,
        budget: &mut usize,
        project: &impl Fn(&[usize]) -> String,
        answer: &mut Option<String>,
    ) -> Option<()> {
        *budget = budget.checked_sub(1)?;
        // Propagate every singleton before branching on the smallest domain.
        let mut queue: Vec<_> = (0..slots.len())
            .filter(|&i| slots[i].is_power_of_two())
            .collect();
        while let Some(i) = queue.pop() {
            let a = slots[i].trailing_zeros() as usize;
            for (j, allowed) in &self.constraints[i] {
                let before = slots[*j];
                slots[*j] &= allowed[a];
                if slots[*j] == 0 {
                    return Some(());
                }
                if slots[*j] != before && slots[*j].is_power_of_two() {
                    queue.push(*j);
                }
            }
        }
        if let Some(i) = (0..slots.len())
            .filter(|&i| slots[i].count_ones() > 1)
            .min_by_key(|&i| slots[i].count_ones())
        {
            for value in bits(slots[i]) {
                let mut next = slots.clone();
                next[i] = 1 << value;
                self.branch(next, budget, project, answer)?;
            }
        } else {
            let assignment = slots
                .iter()
                .map(|m| m.trailing_zeros() as usize)
                .collect::<Vec<_>>();
            let result = project(&assignment);
            if answer.as_ref().is_some_and(|r| *r != result) {
                return None;
            }
            *answer = Some(result);
        }
        Some(())
    }
    fn at(&self, assignment: &[usize], slot: usize) -> &str {
        // Every group uses all slots. A missing slot would be a solver error.
        self.labels[assignment
            .iter()
            .position(|i| *i == slot)
            .expect("all-different group")]
    }
}

pub(super) fn solve(facts: &[&str], query: &str, spec: &str) -> Option<String> {
    let (header, clues) = facts.split_first()?;
    let low = header.to_ascii_lowercase();
    if low.contains("around ") || low.contains("circular ") {
        circle(header, clues, query, spec)
    } else if low.contains("digits ") {
        digits(header, clues, query, spec)
    } else if low.contains("different ") {
        categories(header, clues, query, spec)
    } else if low.contains(':') {
        schedule(header, clues, query, spec)
    } else {
        ordering(header, clues, query, spec)
    }
}

fn single(spec: &str) -> bool {
    spec.is_empty()
        || rule!(
            r"(?:(?:reply|return|give|say|write|answer|output)(?: with)? ",
            r")?(?:only |just )?(?:a |one |the )?name(?: only| alone)?"
        )
        .is_match(spec)
}

fn circle(header: &str, clues: &[&str], query: &str, spec: &str) -> Option<String> {
    let h = rule!(
        r"([a-z0-9]+) (?:[a-z]+ ){1,3}(?:sit|are seated|stand|are ",
        r"arranged) (?:at equal intervals |evenly spaced ",
        r")?(?:around|at|in) (?:a |the )?(?:circular table|round ",
        r"table|circle)"
    )
    .captures(header)?;
    let n = count(&h[1])?;
    let mut p = Puzzle::new(n, 1)?;
    for &clue in clues {
        let c = rule!(
            r"([a-z]+) (?:sits|is|stands|is seated) ",
            r"(opposite|(?:immediately )?(?:counterclockwise|clockwise) ",
            r"(?:from|of)|next to|adjacent to) ",
            r"(both )?([a-z]+)(?: and ([a-z]+))?"
        )
        .captures(clue)?;
        if c.get(3).is_some() != c.get(5).is_some() {
            return None;
        }
        let i = p.register(c.get(1)?.as_str())?;
        for other in [c.get(4), c.get(5)].into_iter().flatten() {
            let j = p.register(other.as_str())?;
            match c[2].to_ascii_lowercase().as_str() {
                "opposite" if n % 2 == 0 => p.rel(i, j, |a, b| (a + n / 2) % n == b)?,
                "next to" | "adjacent to" => {
                    p.rel(i, j, |a, b| (a + 1) % n == b || (b + 1) % n == a)?
                }
                "immediately clockwise from" | "immediately clockwise of" => {
                    p.rel(i, j, |a, b| (b + 1) % n == a)?
                }
                "immediately counterclockwise from" | "immediately counterclockwise of" => {
                    p.rel(i, j, |a, b| (a + 1) % n == b)?
                }
                _ => return None,
            }
        }
    }
    let q = rule!(
        r"who (?:is|sits|stands|is seated) (opposite|immediately ",
        r"clockwise from|immediately counterclockwise from) ([a-z]+)"
    )
    .captures(query)?;
    if !single(spec) {
        return None;
    }
    let offset = match q[1].to_ascii_lowercase().as_str() {
        "opposite" if n % 2 == 0 => n / 2,
        "immediately clockwise from" => 1,
        "immediately counterclockwise from" => n - 1,
        _ => return None,
    };
    let subject = position(&p.labels, &q[2])?;
    // Eliminate rotational symmetry only. Reflection can change the answer.
    p.fix(0, |a| a == 0)?;
    p.solve(|s| p.at(s, (s[subject] + offset) % n).into())
}

fn ordered_spec(spec: &str, n: usize) -> Option<&'static str> {
    let c = rule!(
        r"(?:(?:give|return|write|reply|answer|output|list)(?: with)? ",
        r")?(?:only |just )?(?:the )?(?:([a-z0-9]+) ",
        r")?(?:names|letters|items)",
        r"(?:,? (?:first to last|in order|from first to last))?,? ",
        r"(?:separated by (spaces|commas)|([a-z]+)[ -]separated|with ",
        r"(no) spaces)(?: only)?"
    )
    .captures(spec)?;
    if let Some(len) = c.get(1) {
        if count(len.as_str())? != n {
            return None;
        }
    }
    match c.get(2).or_else(|| c.get(3)).or_else(|| c.get(4))?.as_str() {
        "spaces" | "space" => Some(" "),
        "commas" | "comma" => Some(", "),
        "no" => Some(""),
        _ => None,
    }
}

fn ordering(header: &str, clues: &[&str], query: &str, spec: &str) -> Option<String> {
    let h = rule!(
        r"([a-z0-9]+) ([a-z]+) (?:perform|compete|run|present|speak|",
        r"appear|go|race|play) (?:exactly )?once each"
    )
    .captures(header)?;
    let n = count(&h[1])?;
    let mut p = Puzzle::new(n, 1)?;
    for &clue in clues {
        if let Some(c) = rule!(
            r"(?:exactly )?([a-z0-9]+) ([a-z]+) ",
            r"(?:perform|run|compete|appear|speak|present|are|play|go|race) ",
            r"between ([a-z]+) and ([a-z]+)(?:,? with ([a-z]+) ",
            r"(earlier|first|last|later))?"
        )
        .captures(clue)
        {
            if c[2].trim_end_matches('s') != h[2].trim_end_matches('s') {
                return None;
            }
            let distance = count(&c[1])? + 1;
            let x = p.register(c.get(3)?.as_str())?;
            let y = p.register(c.get(4)?.as_str())?;
            p.rel(x, y, |a, b| a.abs_diff(b) == distance)?;
            if let Some(name) = c.get(5) {
                let who = position(&p.labels, name.as_str())?;
                if who != x && who != y {
                    return None;
                }
                let earlier = (who == x) == matches!(&c[6], "first" | "earlier");
                p.rel(x, y, |a, b| (a < b) == earlier)?;
            }
            continue;
        }
        let c = rule!(
            r"([a-z]+) (?:performs|runs|competes|appears|speaks|presents|",
            r"goes|plays|races|comes|is) ",
            r"(immediately |directly )?(before|after) ([a-z]+)(?: ",
            r"(?:but|and) (before|after) ([a-z]+))?"
        )
        .captures(clue)?;
        let i = p.register(c.get(1)?.as_str())?;
        for (dir, name) in [(3, 4), (5, 6)] {
            if let Some(who) = c.get(name) {
                let j = p.register(who.as_str())?;
                let adjacent = dir == 3 && c.get(2).is_some();
                p.rel(i, j, |a, b| {
                    (a < b) == c[dir].eq_ignore_ascii_case("before")
                        && (!adjacent || a.abs_diff(b) == 1)
                })?;
            }
        }
    }
    if let Some(q) =
        rule!(r"who (?:performs|comes|appears|goes|speaks|is) ([a-z0-9]+)").captures(query)
    {
        if !single(spec) {
            return None;
        }
        let slot = ordinal(&q[1], n)?;
        return p.solve(|s| p.at(s, slot).into());
    }
    if !rule!(
        r"(?:what is|give|find|determine) the (?:running |final ",
        r"|performance |correct |full )?(?:order|sequence)"
    )
    .is_match(query)
    {
        return None;
    }
    let delimiter = ordered_spec(spec, n)?;
    p.solve(|s| {
        (0..n)
            .map(|slot| p.at(s, slot))
            .collect::<Vec<_>>()
            .join(delimiter)
    })
}

fn ordinal(word: &str, n: usize) -> Option<usize> {
    if word.eq_ignore_ascii_case("last") {
        return n.checked_sub(1);
    }
    let i = count(word)?.checked_sub(1)?;
    (i < n).then_some(i)
}

fn digits(header: &str, clues: &[&str], query: &str, spec: &str) -> Option<String> {
    let h = rule!(
        r"(?:an? |the |my |our )?(?:[a-z]+ ){0,2}([a-z]+) ",
        r"(?:uses|contains|has|is made of) (?:the )?digits ([0-9, ",
        r"and]+) exactly once(?: each)?"
    )
    .captures(header)?;
    let values = h
        .get(2)?
        .as_str()
        .split([',', ' '])
        .filter(|w| !w.is_empty() && *w != "and")
        .collect::<Vec<_>>();
    let n = values.len();
    let mut p = Puzzle::new(n, 1)?;
    for (i, &value) in values.iter().enumerate() {
        if value.len() != 1 || !value.as_bytes()[0].is_ascii_digit() || p.register(value)? != i {
            return None;
        }
    }
    let q = rule!(r"(?:what is|find|give) (?:the |this )?(?:[a-z]+ )?([a-z]+)").captures(query)?;
    if !q[1].eq_ignore_ascii_case(&h[1]) {
        return None;
    }
    let fmt = rule!(
        r"(?:return|give|reply with|output|write) (?:only |just ",
        r")?(?:the )?(?:([a-z0-9]+) )?digits(?: only)?"
    )
    .captures(spec)?;
    if let Some(size) = fmt.get(1) {
        if count(size.as_str())? != n {
            return None;
        }
    }
    for &line in clues {
        if let Some(c) = rule!(
            r"(?:its|the) ([a-z0-9]+) digit is ",
            r"(twice|double|triple|[a-z0-9]+ (?:times|more than|less than)) ",
            r"(?:its|the) ([a-z0-9]+) digit"
        )
        .captures(line)
        {
            let a = ordinal(&c[1], n)?;
            let b = ordinal(&c[3], n)?;
            if a == b {
                return None;
            }
            let op = c[2].to_ascii_lowercase();
            let (k, delta) = match op.as_str() {
                "double" | "twice" => (2, 0),
                "triple" => (3, 0),
                _ => {
                    let (amount, action) = op.split_once(' ')?;
                    let amount = count(amount)? as i64;
                    match action {
                        "times" => (amount, 0),
                        "more than" => (1, amount),
                        "less than" => (1, -amount),
                        _ => return None,
                    }
                }
            };
            // Eliminate assignments contradicting the arithmetic for this pair.
            for i in 0..n {
                for j in 0..n {
                    if i != j
                        && values[i].parse::<i64>().ok()?
                            != k * values[j].parse::<i64>().ok()? + delta
                    {
                        p.rel(i, j, |x, y| x != a || y != b)?;
                    }
                }
            }
        } else {
            let c = rule!(
                r"(?:the )?([0-9]) (?:comes|appears|is) (immediately |directly ",
                r")?(before|after) (?:the )?([0-9])"
            )
            .captures(line)?;
            let (i, j) = (position(&values, &c[1])?, position(&values, &c[4])?);
            p.rel(i, j, |a, b| {
                (a < b) == c[3].eq_ignore_ascii_case("before")
                    && (c.get(2).is_none() || a.abs_diff(b) == 1)
            })?;
        }
    }
    p.solve(|s| (0..n).map(|i| p.at(s, i)).collect())
}

fn clock(s: &str) -> Option<usize> {
    let (h, m) = s.split_once(':')?;
    let h: usize = h.parse().ok()?;
    let m: usize = m.parse().ok()?;
    (h < 24 && m < 60).then(|| 60 * h + m)
}

fn schedule(header: &str, clues: &[&str], query: &str, spec: &str) -> Option<String> {
    if !single(spec) {
        return None;
    }
    let c = rule!(
        r"([a-z, ]+) each ([a-z]+) (?:one|a|an) ([a-z]+),? with ",
        r"(?:starts|start times|times) at ([0-9:, and]+)"
    )
    .captures(header)?;
    let labels = names(c.get(1)?.as_str())?;
    let starts = c[4]
        .split([',', ' '])
        .filter(|v| !v.is_empty() && *v != "and")
        .map(clock)
        .collect::<Option<Vec<_>>>()?;
    if starts.len() != labels.len() || starts.windows(2).any(|w| w[0] >= w[1]) {
        return None;
    }
    let n = labels.len();
    let mut p = Puzzle::new(n, 1)?;
    p.labels = labels;
    for &line in clues {
        let (name, clue) = line.split_once(' ')?;
        let i = position(&p.labels, name)?;
        if let Some(r) = rule!(
            r"(?:cannot|does not|can't) (?:take|lead|guide|give) the ",
            r"([a-z0-9]+)(?: or ([a-z0-9]+))? ([a-z]+)"
        )
        .captures(clue)
        {
            if r[3] != c[3] {
                return None;
            }
            for s in [r.get(1), r.get(2)].into_iter().flatten() {
                let slot = ordinal(s.as_str(), n)?;
                p.fix(i, |a| a != slot)?;
            }
        } else if let Some(r) =
            rule!(r"(starts|cannot start|does not start) at ([0-9:]+)").captures(clue)
        {
            let time = clock(&r[2])?;
            p.fix(i, |a| (starts[a] == time) == (&r[1] == "starts"))?;
        } else {
            let r = rule!(
                r"(?:starts|goes|begins) (?:(?:exactly )?([a-z0-9]+) ",
                r"(minutes?|hours?) )?(before|after) ([a-z]+)"
            )
            .captures(clue)?;
            let j = position(&p.labels, &r[4])?;
            let gap = if let Some(k) = r.get(1) {
                Some(count(k.as_str())? * if r[2].starts_with("hour") { 60 } else { 1 })
            } else {
                None
            };
            p.rel(i, j, |a, b| {
                (a < b) == (&r[3] == "before")
                    && gap.is_none_or(|k| starts[a].abs_diff(starts[b]) == k)
            })?;
        }
    }
    let q = rule!(r"who ([a-z]+) the ([0-9:]+) ([a-z]+)").captures(query)?;
    if q[1].trim_end_matches('s') != &c[2] || q[3] != c[3] {
        return None;
    }
    let time = clock(&q[2])?;
    let slot = starts.iter().position(|v| *v == time)?;
    p.solve(|s| p.at(s, slot).into())
}

fn categories(header: &str, clues: &[&str], query: &str, spec: &str) -> Option<String> {
    let c = rule!(
        r"([a-z, ]+) each (used|chose|picked|had) a different ([a-z]+) ",
        r"from ([a-z, ]+)"
    )
    .captures(header)?;
    let people = names(c.get(1)?.as_str())?;
    let labels = names(c.get(4)?.as_str())?;
    let n = people.len();
    if labels.len() != n || n > 6 {
        return None;
    }
    let (values, clues) = clues.split_first()?;
    let v = rule!(
        r"each (won|earned|received) a different ",
        r"(?:prize|amount|award|sum|score) from ([$0-9, and]+)"
    )
    .captures(values)?;
    let money = |w: &str| w.trim_start_matches('$').parse::<i32>().ok();
    let awards = v[2]
        .split([',', ' '])
        .filter(|s| !s.is_empty() && *s != "and")
        .map(money)
        .collect::<Option<Vec<_>>>()?;
    if awards.len() != n
        || awards
            .iter()
            .enumerate()
            .any(|(i, x)| awards[..i].contains(x))
    {
        return None;
    }
    let mut p = Puzzle::new(n, 2)?;
    p.labels = people;
    p.labels.extend(labels);
    for &clue in clues {
        if let Some(r) = rule!(
            r"the ([a-z]+) [a-z]+ (?:won|earned|received) (\$?[0-9]+) ",
            r"(more|less) than ([a-z]+)"
        )
        .captures(clue)
        {
            let i = position(&p.labels[n..], &r[1])? + n;
            let j = position(&p.labels[..n], &r[4])?;
            let diff = money(&r[2])? * if &r[3] == "more" { 1 } else { -1 };
            p.rel(i, j, |a, b| awards[a] - awards[b] == diff)?;
        } else {
            let (who, details) = clue.split_once(' ')?;
            let i = position(&p.labels[..n], who)?;
            for detail in details.split(" and ") {
                if let Some(r) = rule!(r"(used|chose|picked|had) ([a-z]+)").captures(detail) {
                    if r[1] != c[2] {
                        return None;
                    }
                    let j = position(&p.labels[n..], &r[2])? + n;
                    p.rel(i, j, |a, b| a == b)?;
                } else {
                    let r = rule!(r"(won|earned|received) (more|less) than ([a-z]+)")
                        .captures(detail)?;
                    if r[1] != v[1] {
                        return None;
                    }
                    let j = position(&p.labels[..n], &r[3])?;
                    p.rel(i, j, |a, b| (awards[a] > awards[b]) == (&r[2] == "more"))?;
                }
            }
        }
    }
    let q = rule!(
        r"(?:what|which) ([a-z]+) did the (\$?[0-9]+) winner ",
        r"(?:use|choose|pick|have)"
    )
    .captures(query)?;
    let f = rule!(
        r"(?:give|reply|answer|return)(?: with)? (?:just |only )?(?:the ",
        r")?([a-z]+)(?: only)?"
    )
    .captures(spec)?;
    if q[1] != c[3] || f[1] != c[3] {
        return None;
    }
    let amount = money(&q[2])?;
    let slot = awards.iter().position(|v| *v == amount)?;
    p.solve(|s| {
        p.labels[n + s[n..]
            .iter()
            .position(|i| *i == slot)
            .expect("all-different group")]
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domains_skip_contradictions_and_require_a_forced_projection() {
        let mut p = Puzzle::new(3, 1).unwrap();
        p.labels = vec!["a", "b", "c"];
        p.fix(1, |x| x == 2).unwrap();
        assert_eq!(p.solve(|s| p.at(s, 0).to_string()), None);
        assert_eq!(p.solve(|s| p.at(s, 2).to_string()).as_deref(), Some("b"));
        p.fix(0, |x| x == 2).unwrap();
        assert_eq!(p.solve(|s| p.at(s, 2).to_string()), None);
    }
    #[test]
    fn changed_domains_and_clues() {
        assert_eq!(
            circle(
                "Four players stand around a circle",
                &[
                    "Ben stands opposite Eve",
                    "Ian stands opposite Una",
                    "Ian stands next to Ben"
                ],
                "Who stands opposite Ian",
                "One name only"
            )
            .as_deref(),
            Some("Una")
        );
        assert_eq!(
            digits(
                "A code uses the digits 1, 2 and 6 exactly once",
                &["Its first digit is triple the last digit"],
                "What is the code",
                "Write the three digits"
            )
            .as_deref(),
            Some("612")
        );
        assert_eq!(
            ordering(
                "Three speakers present once each",
                &["Val comes after Zen", "Zen is directly after Uri"],
                "What is the sequence",
                "List the names in order, separated by spaces"
            )
            .as_deref(),
            Some("Uri Zen Val")
        );
        assert_eq!(
            schedule(
                "Pia, Bo and Chi each lead one session with starts at 10:00, 10:10 and 10:30",
                &["Chi begins exactly 20 minutes after Bo"],
                "Who leads the 10:00 session",
                "Return only the name"
            )
            .as_deref(),
            Some("Pia")
        );
        assert_eq!(
            categories(
                "Neo and Kim each chose a different color from red and blue",
                &[
                    "Each earned a different award from 8 and 15",
                    "Kim chose red and earned more than Neo"
                ],
                "Which color did the 8 winner choose",
                "Give only the color"
            )
            .as_deref(),
            Some("blue")
        );
    }
}
