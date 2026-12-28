//! Truth-table entailment for small sets of parsed propositional clauses.
//! An implication rules out the antecedent with a false consequent. Its
//! converse is not implicitly true. Reject inconsistent premises.
use super::{count, names, position, unique};

#[derive(Clone, Copy)]
struct Lit(u16, bool);
impl Lit {
    fn neg(self) -> Self {
        Self(self.0, !self.1)
    }
    fn holds(self, mask: u16) -> bool {
        (mask & self.0 != 0) == self.1
    }
}

#[derive(Default)]
struct Logic {
    atoms: Vec<String>,
    clauses: Vec<(u16, u16)>,
}
impl Logic {
    fn atom(&mut self, name: &str) -> Option<Lit> {
        let index = if let Some(i) = self.atoms.iter().position(|s| s == name) {
            i
        } else {
            if self.atoms.len() >= 14 || name.is_empty() || name.len() > 72 {
                return None;
            }
            self.atoms.push(name.to_owned());
            self.atoms.len() - 1
        };
        Some(Lit(1 << index, true))
    }
    fn clause(&mut self, lits: &[Lit]) {
        let (mut pos, mut neg) = (0, 0);
        for &Lit(flag, positive) in lits {
            if positive {
                pos |= flag;
            } else {
                neg |= flag;
            }
        }
        self.clauses.push((pos, neg));
    }
    fn implies(&mut self, when: Lit, then: Lit) {
        self.clause(&[when.neg(), then]);
    }
    fn models(&self) -> impl Iterator<Item = u16> + '_ {
        (0..(1u16 << self.atoms.len())).filter(|m| {
            self.clauses
                .iter()
                .all(|(pos, neg)| (*m & pos != 0) || (!*m & neg != 0))
        })
    }
    fn query(&self, lit: Lit, mode: &str) -> Option<String> {
        let mut possible = [false, false];
        for m in self.models() {
            possible[usize::from(lit.holds(m))] = true;
        }
        let disposition = match possible {
            [true, true] => "optional",
            [false, true] => "required",
            [true, false] => "impossible",
            [false, false] => return None,
        };
        Some(
            match mode {
                "required" => {
                    if !possible[0] {
                        "yes"
                    } else {
                        "no"
                    }
                }
                "possible" => {
                    if possible[1] {
                        "yes"
                    } else {
                        "no"
                    }
                }
                "classify" => disposition,
                _ => return None,
            }
            .into(),
        )
    }
}

// Selection problems constrain the number of true propositions. Return a
// list only when exactly one assignment satisfies the complete constraints.
fn selection(facts: &[&str], query: &str, spec: &str) -> Option<String> {
    let h = rule!(
        r"exactly ([a-z0-9]+) of ([a-z, ]+) (?:must|will) ",
        r"(serve|join|attend|compete|participate|be selected|be ",
        r"chosen|sit|play)",
        r"(?: (?:in|on|at) (?:the|a|an) [a-z]+)?"
    )
    .captures(facts.first()?)?;
    let n = count(&h[1])?;
    let mut people = names(h.get(2)?.as_str())?;
    let verb = h[3].to_ascii_lowercase();
    let q = rule!(r"who (?:will |must )?([a-z]+(?: [a-z]+)?)").captures(query)?;
    let called = q[1].to_ascii_lowercase();
    if called != verb && called != format!("{verb}s") {
        return None;
    }
    let f = rule!(
        r"(?:give|return|write|list|output|reply)(?: with)? (?:just ",
        r"|only )?(?:the )?(?:([a-z0-9]+) )?names ",
        r"(?:in alphabetical order|alphabetically),? (?:separated by ",
        r"(spaces|commas)|([a-z]+)[ -]separated)"
    )
    .captures(spec)?;
    if let Some(number) = f.get(1) {
        if count(number.as_str())? != n {
            return None;
        }
    }
    let delimiter = match f.get(2).or_else(|| f.get(3))?.as_str() {
        "spaces" | "space" => " ",
        "commas" | "comma" => ", ",
        _ => return None,
    };
    if n == 0 || n > people.len() {
        return None;
    }
    people.sort_unstable_by_key(|s| s.to_ascii_lowercase());
    let mut rules = Logic::default();
    let vars = people
        .iter()
        .map(|name| rules.atom(name))
        .collect::<Option<Vec<_>>>()?;
    let lookup = |name: &str| position(&people, name).map(|i| vars[i]);
    for line in &facts[1..] {
        if let Some(c) = rule!(
            r"([a-z]+) and ([a-z]+) (?:either )?both ([a-z]+(?: [a-z]+)?) ",
            r"or (?:both (?:sit out|stay home)|neither does|neither do|both ",
            r"do not)"
        )
        .captures(line)
        {
            if c[3].to_ascii_lowercase() != verb {
                return None;
            }
            let (x, y) = (lookup(&c[1])?, lookup(&c[2])?);
            rules.implies(x, y);
            rules.implies(y, x);
        } else if let Some(c) = rule!(
            r"([a-z]+) (?:will |may |can )?([a-z]+(?: [a-z]+)?) only if ",
            r"([a-z]+) (?:does|will|does too|does as well)"
        )
        .captures(line)
        {
            if c[2].to_ascii_lowercase() != verb {
                return None;
            }
            rules.implies(lookup(&c[1])?, lookup(&c[3])?);
        } else if let Some(c) = rule!(
            r"([a-z]+) (?:cannot|can't|must not|will not) ([a-z]+(?: ",
            r"[a-z]+)?) (?:with|alongside) ([a-z]+)"
        )
        .captures(line)
        {
            if c[2].to_ascii_lowercase() != verb {
                return None;
            }
            rules.clause(&[lookup(&c[1])?.neg(), lookup(&c[3])?.neg()]);
        } else {
            let c = rule!(r"([a-z]+) (must|will|cannot|must not) ([a-z]+(?: [a-z]+)?)")
                .captures(line)?;
            if c[3].to_ascii_lowercase() != verb {
                return None;
            }
            let v = lookup(&c[1])?;
            rules.clause(&[if matches!(&c[2], "must" | "will") {
                v
            } else {
                v.neg()
            }]);
        }
    }
    let mask = unique(
        rules
            .models()
            .filter(|mask| mask.count_ones() as usize == n),
    )?;
    Some(
        people
            .iter()
            .zip(vars)
            .filter_map(|(&s, v)| v.holds(mask).then_some(s))
            .collect::<Vec<_>>()
            .join(delimiter),
    )
}

fn yes_no(spec: &str) -> bool {
    spec.is_empty()
        || rule!(
            r"(?:(?:give|answer|return|respond|write|reply)(?: with)? ",
            r")?(?:only |just )?(?:yes or no|yes/no)(?: only| alone)?"
        )
        .is_match(spec)
}

fn state(rules: &mut Logic, subject: &str, predicate: &str) -> Option<Lit> {
    let (predicate, invert) = predicate
        .strip_prefix("not ")
        .map(|s| (s, true))
        .unwrap_or((predicate, false));
    let (word, negative) = match predicate {
        "off" => ("on", true),
        "stopped" => ("running", true),
        "closed" => ("open", true),
        "open" | "on" | "running" | "sounding" | "active" | "ringing" | "lit" | "locked"
        | "enabled" => (predicate, false),
        "inactive" => ("active", true),
        "unlocked" => ("locked", true),
        "disabled" => ("enabled", true),
        other => (other, false),
    };
    let v = rules.atom(&format!("{subject}:{word}"))?;
    Some(if negative ^ invert { v.neg() } else { v })
}

fn statement(rules: &mut Logic, text: &str) -> Option<Lit> {
    let c = rule!(r"(?:the )?([a-z]+(?: [a-z]+)?) is ((?:not )?[a-z]+)").captures(text)?;
    state(rules, &c[1], &c[2])
}

fn systems(facts: &[String], query: &str) -> Option<String> {
    let mut rules = Logic::default();
    for fact in facts {
        if let Some(branch) = fact.strip_prefix("if ") {
            let (cond, effects) = branch.split_once(", ")?;
            let cond = statement(&mut rules, cond)?;
            let effects = effects.strip_prefix("then ").unwrap_or(effects);
            let effects = effects
                .strip_suffix(", possibly both")
                .or_else(|| effects.strip_suffix(" or both"))
                .unwrap_or(effects);
            let mut clause = vec![cond.neg()];
            for part in effects.split(" or ") {
                clause.push(statement(&mut rules, part)?);
            }
            rules.clause(&clause);
        } else if let Some(c) = rule!(
            r"(?:a|an|the) ([a-z]+) ([a-z]+(?: [a-z]+)??) (?:always )?",
            r"(stops|starts|sounds|opens|closes|rings|locks|unlocks|",
            r"activates|deactivates|enables|disables|lights) (?:the ",
            r")?([a-z]+(?: [a-z]+)?)"
        )
        .captures(fact)
        {
            let result = match &c[3] {
                "stops" => "stopped",
                "starts" => "running",
                "sounds" => "sounding",
                "rings" => "ringing",
                "opens" => "open",
                "closes" => "closed",
                "locks" => "locked",
                "unlocks" => "unlocked",
                "activates" => "active",
                "deactivates" => "inactive",
                "enables" => "enabled",
                "disables" => "disabled",
                "lights" => "lit",
                _ => return None,
            };
            let a = state(&mut rules, &c[2], &c[1])?;
            let b = state(&mut rules, &c[4], result)?;
            rules.implies(a, b);
        } else {
            for clause in fact.split(" and ") {
                let v = statement(&mut rules, clause)?;
                rules.clause(&[v]);
            }
        }
    }
    let q = rule!(
        r"(must|can|could) (?:the )?([a-z]+(?: [a-z]+)?) be ((?:not ",
        r")?[a-z]+)"
    )
    .captures(query)?;
    let target = state(&mut rules, &q[2], &q[3])?;
    if !rules
        .clauses
        .iter()
        .any(|&(yes, no)| (yes | no) & target.0 != 0)
    {
        return None;
    }
    rules.query(
        target,
        if &q[1] == "must" {
            "required"
        } else {
            "possible"
        },
    )
}

// Track one named class and one witness to that class. Universal clauses
// apply to this witness, so the exception in "unless" must not be dropped.
fn exceptions(facts: &[String], query: &str) -> Option<String> {
    let mut rules = Logic::default();
    let mut class = None;
    let mut witness = false;
    for fact in facts {
        if let Some(c) = rule!(r"([a-z]+) ([a-z]+)s are ((?:not )?[a-z]+)").captures(fact) {
            let noun = c.get(2)?.as_str();
            if *class.get_or_insert(noun) != noun {
                return None;
            }
            let a = rules.atom(&c[1])?;
            let b = rules.atom(c[3].strip_prefix("not ").unwrap_or(&c[3]))?;
            rules.implies(a, if c[3].starts_with("not ") { b.neg() } else { b });
        } else if let Some(c) =
            rule!(r"([a-z]+) ([a-z]+)s (?:need|require) ([a-z]+)(?: unless ([a-z]+))?")
                .captures(fact)
        {
            if class? != &c[2] {
                return None;
            }
            let a = rules.atom(&c[1])?;
            let b = rules.atom(&format!("need:{}", &c[3]))?;
            let mut clause = vec![a.neg(), b];
            if let Some(unless) = c.get(4) {
                clause.push(rules.atom(unless.as_str())?);
            }
            rules.clause(&clause);
        } else if let Some(c) = rule!(
            r"no ([a-z]+) (?:needing|requiring) ([a-z]+) can ([a-z]+)( ",
            r"[a-z]+(?: [a-z]+){0,3})?"
        )
        .captures(fact)
        {
            if class? != &c[1] {
                return None;
            }
            let a = rules.atom(&format!("need:{}", &c[2]))?;
            let b = rules.atom(&format!("{}{}", &c[3], c.get(4).map_or("", |m| m.as_str())))?;
            rules.implies(a, b.neg());
        } else {
            let c = rule!(r"an? ([a-z]+) ([a-z]+) ([a-z]+)( [a-z]+(?: [a-z]+){0,3})?")
                .captures(fact)?;
            if witness || class? != &c[2] {
                return None;
            }
            witness = true;
            let a = rules.atom(&c[1])?;
            let past = c[3].strip_suffix("ed")?;
            let tail = c.get(4).map_or("", |m| m.as_str());
            let mut choices = vec![past.to_owned(), format!("{past}e")];
            if past.len() >= 2 && past.as_bytes()[past.len() - 1] == past.as_bytes()[past.len() - 2]
            {
                choices.push(past[..past.len() - 1].to_owned());
            }
            let verb = unique(
                choices
                    .into_iter()
                    .map(|s| format!("{s}{tail}"))
                    .filter(|s| rules.atoms.contains(s)),
            )?;
            let b = rules.atom(&verb)?;
            rules.clause(&[a]);
            rules.clause(&[b]);
        }
    }
    let q = rule!(r"(must|could|can) it (?:have been|be) ([a-z]+)").captures(query)?;
    if !witness || !rules.atoms.iter().any(|a| a == &q[2]) {
        return None;
    }
    let target = rules.atom(&q[2])?;
    rules.query(
        target,
        if &q[1] == "must" {
            "required"
        } else {
            "possible"
        },
    )
}

fn disposition(facts: &[String], query: &str, spec: &str) -> Option<String> {
    if !spec.is_empty()
        && !rule!(
            r"(?:give|return|reply|answer|output)(?: with)? (?:one of ",
            r"(?:those|the) three words|one word)(?: only)?"
        )
        .is_match(spec)
    {
        return None;
    }
    let q = rule!(
        r"(?:under (?:these|the) rules(?: alone)?, )?is ([a-z]+) ",
        r"([a-z]+) required, optional,? or impossible for (?:this|the) ",
        r"([a-z]+)"
    )
    .captures(query)?;
    let verb = q[1].strip_suffix("ing")?;
    let noun = &q[3];
    let mut rules = Logic::default();
    for fact in facts {
        if let Some(c) = rule!(r"an? ([a-z]+) may ([a-z]+) ([a-z]+) only if it ([a-z]+)s ([a-z]+)")
            .captures(fact)
        {
            if &c[1] != noun || &c[2] != verb || &c[4] != verb {
                return None;
            }
            let a = rules.atom(&c[3])?;
            let b = rules.atom(&c[5])?;
            rules.implies(a, b);
        } else if let Some(c) = rule!(
            r"every ([a-z]+) ([a-z]+)ing ([a-z]+) must ([a-z]+) ([a-z]+(?: ",
            r"or [a-z]+)+)"
        )
        .captures(fact)
        {
            if &c[1] != noun || &c[2] != verb || &c[4] != verb {
                return None;
            }
            let a = rules.atom(&c[3])?;
            let mut clause = vec![a.neg()];
            for product in c[5].strip_suffix(" or both").unwrap_or(&c[5]).split(" or ") {
                clause.push(rules.atom(product)?);
            }
            rules.clause(&clause);
        } else {
            let c = rule!(r"this ([a-z]+) ([a-z]+)s ((?:no )?[a-z]+(?: and (?:no )?[a-z]+)*)")
                .captures(fact)?;
            if &c[1] != noun || &c[2] != verb {
                return None;
            }
            for term in c[3].split(" and ") {
                let item = rules.atom(term.strip_prefix("no ").unwrap_or(term))?;
                rules.clause(&[if term.starts_with("no ") {
                    item.neg()
                } else {
                    item
                }]);
            }
        }
    }
    let target = rules.atom(&q[2])?;
    rules.query(target, "classify")
}

pub(super) fn solve(facts: &[&str], query: &str, spec: &str) -> Option<String> {
    if facts.first()?.to_ascii_lowercase().starts_with("exactly ") {
        return selection(facts, query, spec);
    }
    let facts = facts
        .iter()
        .map(|f| f.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let query = query.to_ascii_lowercase();
    if query.contains("required,") {
        return disposition(&facts, &query, spec);
    }
    if !yes_no(spec) {
        return None;
    }
    if facts.iter().any(|f| f.starts_with("if ")) {
        systems(&facts, &query)
    } else {
        exceptions(&facts, &query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entailment_and_exceptions() {
        let fact = [
            "If the switch is on, the gate is open or the bell is active",
            "An open gate always stops the motor",
            "The switch is on and the motor is running",
        ];
        assert_eq!(
            solve(&fact, "Must the bell be active", "Reply with yes or no").as_deref(),
            Some("yes")
        );
        assert_eq!(
            solve(&fact[..2], "Must the bell be active", "Answer yes/no").as_deref(),
            Some("no")
        );
        assert_eq!(
            solve(&fact, "Must the alarm be sounding", "Yes or no"),
            None
        );
        let fact = [
            "Large boxes are checked",
            "Checked boxes need inspection unless cleared",
            "No box needing inspection can move today",
            "A large box moved today",
        ];
        assert!(solve(&fact, "Must it be cleared", "").is_none()); // irregular plural
        let fact = [
            "Large parcels are checked",
            "Checked parcels require inspection unless cleared",
            "No parcel requiring inspection can move today",
            "A large parcel moved today",
        ];
        assert_eq!(
            solve(&fact, "Must it be cleared", "").as_deref(),
            Some("yes")
        );
        assert!(solve(&fact, "Must it be checked", "Give a full explanation").is_none());
    }
    #[test]
    fn selection_and_classification() {
        let facts = [
            "Exactly two of Lee, Jo and Kit will join",
            "Jo cannot join with Lee",
            "Jo cannot join with Kit",
        ];
        assert_eq!(
            solve(
                &facts,
                "Who joins",
                "Return the names alphabetically separated by commas"
            )
            .as_deref(),
            Some("Kit, Lee")
        );
        assert!(solve(
            &facts[..2],
            "Who joins",
            "Return the names alphabetically separated by commas"
        )
        .is_none());
        let query = "Is selling milk required, optional or impossible for this store";
        for (extra, result) in [
            ("This store sells sugar", "optional"),
            ("This store sells no sugar", "impossible"),
            ("This store sells milk", "required"),
        ] {
            assert_eq!(
                solve(
                    &["A store may sell milk only if it sells sugar", extra],
                    query,
                    ""
                )
                .as_deref(),
                Some(result)
            );
        }
        assert!(solve(
            &[
                "A store may sell milk only if it sells sugar",
                "This store sells milk and no sugar"
            ],
            query,
            ""
        )
        .is_none());
    }
}
