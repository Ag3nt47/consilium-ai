//! Verify invariants of single-blank updates. Never rank options by position
//! or accept an update simply because it works on the one supplied example.
use super::{expression, ident, numbers, unique, Expr};

fn plus_one(v: &Expr<'_>, term: &Expr<'_>) -> bool {
    matches!(v,Expr::Binary("+",l,r) if
        (**l==Expr::Constant(1) && &**r==term) || (**r==Expr::Constant(1) && &**l==term))
}

fn range_update(intro: &str, source: &[&str], choices: &[(&str, &str)]) -> Option<String> {
    let h = rule!(
        r"(?:an? |the )?(inclusive|half-open) range (?:update|addition) ",
        r"on a zero-based array uses a difference array\. ",
        r"for a length[- ]([0-9]+) array (?:starting at zero|of zeros), ",
        r"which (?:line|update) fills the blank before the prefix sum ",
        r"step\? ",
        r"(?:reply|answer|give|return) (?:only )?(?:with )?(?:[a-z](?:, ",
        r"[a-z])*,? or [a-z]|(?:the |its )?letter)(?: only)?"
    )
    .captures(intro)?;
    let inclusive = h[1].eq_ignore_ascii_case("inclusive");
    let n = h[2].parse::<usize>().ok()?;
    let [data, iteration, first, hole, output] = source else {
        return None;
    };
    let (array, values) = data.split_once('=')?;
    let array = array.trim();
    if !ident(array)
        || !(1..=255).contains(&n)
        || numbers(values.trim())? != vec![0; n + 1]
        || hole.trim() != "___"
    {
        return None;
    }
    let each = rule!(r"for ([a-z_]+), *([a-z_]+), *([a-z_]+) in \[(.+)\]:").captures(iteration)?;
    let (l, r, x) = (&each[1], &each[2], &each[3]);
    if l == r || l == x || r == x || [l, r, x].contains(&array) {
        return None;
    }
    let mut updates = &each[4];
    while !updates.is_empty() {
        let (tuple, tail) = updates.trim().strip_prefix('(')?.split_once(')')?;
        let triple = tuple
            .split(',')
            .map(|s| s.trim().parse::<i32>().ok())
            .collect::<Option<Vec<_>>>()?;
        let [lo, hi, _] = triple.as_slice() else {
            return None;
        };
        if *lo < 0 || lo > hi || *hi >= n as i32 + i32::from(!inclusive) {
            return None;
        }
        updates = if tail.is_empty() {
            ""
        } else {
            tail.trim().strip_prefix(',')?
        };
    }
    let compact = |s: &str| s.split_ascii_whitespace().collect::<String>();
    if compact(first) != format!("{array}[{l}]+={x}")
        || compact(output) != format!("returnfirst{n}elementsofcumulative_sum({array})")
    {
        return None;
    }
    // The jump at the start must be cancelled exactly at the first excluded
    // position. The value of the jump and the interval length are arbitrary.
    let mut accepted = vec![];
    for &(letter, choice) in choices {
        let (target, amount, op) = if let Some((lhs, rhs)) = choice.split_once("-=") {
            (lhs, rhs, true)
        } else {
            let (lhs, rhs) = choice.split_once("+=")?;
            (lhs, rhs, false)
        };
        if amount.trim() != x {
            return None;
        }
        let Expr::Index(dst, index) = expression(target)? else {
            return None;
        };
        if dst != array {
            return None;
        }
        let correct = if inclusive {
            plus_one(&index, &Expr::Var(r))
        } else {
            *index == Expr::Var(r)
        };
        if op && correct {
            accepted.push(letter);
        }
    }
    unique(accepted).map(str::to_owned)
}

fn window_update(intro: &str, source: &[&str], choices: &[(&str, &str)]) -> Option<String> {
    if !rule!(
        r"(?:i need|find|compute|calculate) the length of the longest ",
        r"(?:substring|subarray) without (?:repeated|duplicate) ",
        r"(?:characters|elements|values)\. ",
        r"using zero-based indices, which update works for every ",
        r"(?:string|array|input)(?:, including '[a-z0-9]+')?\? ",
        r"(?:reply|answer|give|return)(?: only)?(?: with)? (?:its |the ",
        r")?letter(?: only)?"
    )
    .is_match(intro)
    {
        return None;
    }
    let [init, table, iteration, condition, blank, remember, longest] = source else {
        return None;
    };
    let vars = rule!(r"([a-z_]+) *= *([a-z_]+) *= *0").captures(init)?;
    let (left, best) = (&vars[1], &vars[2]);
    let seen = table.split_once('=')?;
    if seen.1.trim() != "{}" || !ident(seen.0.trim()) {
        return None;
    }
    let seen = seen.0.trim();
    let loop_vars =
        rule!(r"for ([a-z_]+), *([a-z_]+) in enumerate\(([a-z_]+)\):").captures(iteration)?;
    let (index, key) = (&loop_vars[1], &loop_vars[2]);
    let all = [left, best, seen, index, key, &loop_vars[3]];
    if !all.iter().enumerate().all(|(i, s)| !all[..i].contains(s)) {
        return None;
    }
    if condition.split_ascii_whitespace().collect::<Vec<_>>()
        != ["if", key, "in", &format!("{seen}:")]
        || blank.trim() != "___"
    {
        return None;
    }
    let compact = |s: &str| s.split_ascii_whitespace().collect::<String>();
    if compact(remember) != format!("{seen}[{key}]={index}")
        || compact(longest) != format!("{best}=max({best},{index}-{left}+1)")
    {
        return None;
    }
    let previous = Expr::Index(seen, Box::new(Expr::Var(key)));
    let lower = Expr::Var(left);
    let mut accepted = vec![];
    for &(letter, choice) in choices {
        let (target, update) = choice.split_once('=')?;
        if target.trim() != left {
            return None;
        }
        let expr = expression(update)?;
        // On a repeat, the minimal valid left boundary is the larger of
        // the current boundary and one past the prior occurrence.
        match expr {
            Expr::Binary("max", a, b)
                if (*a == lower && plus_one(&b, &previous))
                    || (*b == lower && plus_one(&a, &previous)) =>
            {
                accepted.push(letter)
            }
            Expr::Binary("max" | "min", a, b)
                if [&*a, &*b].iter().all(|term| {
                    **term == lower || **term == previous || plus_one(term, &previous)
                }) => {}
            term if term == previous || term == lower || plus_one(&term, &previous) => (),
            _ => return None,
        }
    }
    unique(accepted).map(str::to_owned)
}

pub(super) fn solve(intro: &str, lines: &[&str]) -> Option<String> {
    let split = lines
        .iter()
        .position(|line| line.as_bytes().get(1) == Some(&b')'))?;
    let (source, options) = lines.split_at(split);
    if !(2..=8).contains(&options.len()) {
        return None;
    }
    let mut choices = vec![];
    for line in options {
        let (letter, statement) = line.split_once(')')?;
        if letter.len() != 1
            || !letter.as_bytes()[0].is_ascii_uppercase()
            || choices.iter().any(|&(s, _)| s == letter)
        {
            return None;
        }
        choices.push((letter, statement.trim()));
    }
    if intro.to_ascii_lowercase().contains("difference array") {
        range_update(intro, source, &choices)
    } else {
        window_update(intro, source, &choices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_of_notation_order_and_convention() {
        let intro="An inclusive range addition on a zero-based array uses a difference array. For a length 2 array of zeros, which update fills the blank before the prefix sum step? Reply with the letter only";
        let source = [
            "acc = [0,0,0]",
            "for a,b,k in [(0,1,2)]:",
            " acc[a] += k",
            " ___",
            "return first 2 elements of cumulative_sum(acc)",
        ];
        let options = [("X", "acc[1+b]-=k"), ("Y", "acc[b]-=k")];
        assert_eq!(range_update(intro, &source, &options).as_deref(), Some("X"));
        assert_eq!(
            range_update(&intro.replace("inclusive", "half-open"), &source, &options).as_deref(),
            Some("Y")
        );
        let intro="Compute the length of the longest subarray without duplicate elements. Using zero-based indices, which update works for every input? Return the letter only";
        let source = [
            "start=longest=0",
            "positions = {}",
            "for j,x in enumerate(data):",
            "  if x in positions:",
            "    ___",
            "  positions[x]=j",
            "  longest = max(longest, j - start + 1)",
        ];
        let mut options = [
            ("G", "start=max(positions[x]+1, start)"),
            ("F", "start=positions[x]+1"),
        ];
        assert_eq!(
            window_update(intro, &source, &options).as_deref(),
            Some("G")
        );
        options[1] = ("F", "start=max(start, 1+positions[x])");
        assert!(window_update(intro, &source, &options).is_none());
    }
}
