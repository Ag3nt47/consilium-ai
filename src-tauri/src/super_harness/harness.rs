//! Shared, stateless Super Harness. No file, model or network access.
#[path = "exact.rs"]
mod exact;

#[derive(Debug)]
pub struct Plan {
    pub route: &'static str,
    pub answer: Option<String>,
    pub hint: String,
    /// Line and column of an input diagnostic, never its file path.
    pub location: Option<(u32, u32)>,
}

fn direct(route: &'static str, answer: String) -> Plan {
    Plan {
        route,
        answer: Some(answer),
        hint: String::new(),
        location: None,
    }
}

// Kahn's algorithm, with stable ties and an explicit warning when the order isn't unique.
fn order(input: &str) -> Option<String> {
    let mut names = Vec::new();
    let mut edges = Vec::new();
    for pair in input.split(',').take(65) {
        let (a, b) = pair.split_once('<')?;
        let mut id = |name: &str| {
            let name = name.trim();
            if name.is_empty()
                || name.len() > 24
                || !name.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_')
            {
                return None;
            }
            if let Some(i) = names.iter().position(|n| n == name) {
                return Some(i);
            }
            names.push(name.to_owned());
            Some(names.len() - 1)
        };
        edges.push((id(a)?, id(b)?));
    }
    if edges.len() > 64 {
        return None;
    }
    let mut sorted = Vec::new();
    let mut unique = true;
    while sorted.len() < names.len() {
        let mut ready = (0..names.len()).filter(|i| {
            !sorted.contains(i) && !edges.iter().any(|(a, b)| b == i && !sorted.contains(a))
        });
        let Some(next) = ready.next() else {
            return Some("No valid order (cyclic constraints).".into());
        };
        unique &= ready.next().is_none();
        sorted.push(next);
    }
    let label = if unique {
        "Only order"
    } else {
        "One valid order"
    };
    Some(format!(
        "{label} → {}",
        sorted
            .iter()
            .map(|&i| names[i].as_str())
            .collect::<Vec<_>>()
            .join(" → ")
    ))
}

fn diagnostic(text: &str) -> Option<(u32, u32)> {
    for line in text.lines().take(128) {
        if let Some((_, n)) = line.split_once("\", line ") {
            if let Ok(row) = n.split(',').next().unwrap_or("").trim().parse() {
                return Some((row, 0));
            }
        }
        for token in line.split_whitespace() {
            let mut parts = token.trim_matches(['(', ')', ':', ',']).rsplitn(3, ':');
            if let (Some(col), Some(row), Some(file)) = (parts.next(), parts.next(), parts.next()) {
                if file.contains('.') {
                    if let (Ok(row), Ok(col)) = (row.parse(), col.parse()) {
                        return Some((row, col));
                    }
                }
            }
        }
    }
    None
}

fn skill(t: &str) -> (&'static str, &'static str) {
    let any = |terms: &[&str]| terms.iter().any(|s| t.contains(s));
    if any(&[
        "only json",
        "json only",
        "only a json",
        "only valid json",
        "json and nothing else",
        "only csv",
        "csv only",
        "only xml",
        "xml only",
    ]) {
        return ("pass", "");
    }
    if any(&[
        "traceback (most recent",
        "typeerror:",
        "indexerror:",
        "keyerror:",
        "error[e",
        "error ts",
        "panic:",
        "panicked at",
        "stack trace",
        "debug ",
        "fix the bug",
        "segmentation fault",
        "assertionerror",
        "exception:",
    ]) {
        (
            "debug",
            if any(&["indexerror:", "out of bounds", "off-by-one"]) {
                "Check empty input and the last valid index. Reproduce at the boundary, then test the fix."
            } else if any(&["undefined", "none", "null"]) {
                "Trace where the missing value originates. Test absent and present inputs before claiming a fix."
            } else {
                "Trace the first failing project frame to its cause. Give a minimal fix and a regression check."
            },
        )
    } else if any(&[
        "code review",
        "review this code",
        "review the diff",
        "review this patch",
        "review this function",
    ]) {
        ("review","Prioritize concrete regressions. Cite the line, failing input and expected behavior. Avoid speculative findings.")
    } else if any(&["unit test", "test cases", "write tests", "regression test"]) {
        ("test","Use the existing test framework. Check a normal case, a boundary and a failure with explicit assertions.")
    } else if any(&["sql query", "select * from", "sql join", "write sql"]) {
        (
            "sql",
            "Check join cardinality, nulls and duplicates. Use parameters for external values.",
        )
    } else if any(&[
        "refactor",
        "implement ",
        "fix ",
        "function ",
        "write code",
        "write a script",
        "python ",
        "typescript ",
        "rust ",
        "javascript ",
        "fn ",
        "def ",
        ".rs ",
        ".py ",
        ".tsx ",
    ]) {
        ("code","Preserve the public API. Cover a boundary case. Distinguish proposed tests from checks actually run.")
    } else if any(&["compare ", "trade-off", "tradeoff", "versus ", " vs "]) {
        ("compare","Use the same criteria for each option. Name the constraint that changes the recommendation.")
    } else if any(&[
        "prove ",
        "deduce ",
        "reasoning",
        "logic puzzle",
        "probability",
        "how many ",
        "calculate ",
        "solve ",
        "at least ",
        "at most ",
        "what is the total",
    ]) {
        ("reason","Check each constraint and unit. Verify by substitution or a counterexample before answering.")
    } else if any(&["summarize", "summarise", "meeting notes", "extract action"]) {
        ("summary","Preserve names, amounts and dates. Separate decisions from open questions. Use only supplied facts.")
    } else if any(&[
        "make a plan",
        "plan a ",
        "create a plan",
        "schedule ",
        "prioritize ",
    ]) {
        ("plan","Order by dependencies. Flag missing prerequisites and give a measurable completion check.")
    } else if any(&["rewrite ", "draft an ", "write an email", "edit this"]) {
        ("write","Preserve facts and commitments. Match audience and length. Return the requested text directly.")
    } else {
        ("pass", "")
    }
}

/// Bound the work even for a pasted transcript. Never truncate a task before solving it.
pub fn plan(task: &str) -> Plan {
    let task = task.trim();
    if task.len() <= 4096 {
        if let Some(result) = exact::solve(task) {
            return direct("math", result);
        }
        if let Some(result) = task.strip_prefix("/order ").and_then(order) {
            return direct("order", result);
        }
    }
    if task.len() <= 65536 {
        if let Some(input) = task.strip_prefix("/json ") {
            return match serde_json::from_str::<serde_json::Value>(input) {
                Ok(_) => direct("json", "Valid JSON.".into()),
                Err(e) => {
                    let mut p = direct(
                        "json",
                        format!("Invalid JSON at line {}, column {}.", e.line(), e.column()),
                    );
                    p.location = Some((e.line() as u32, e.column() as u32));
                    p
                }
            };
        }
    }
    let excerpt = &task[..task.floor_char_boundary(task.len().min(8192))];
    let (mut route, guide) = skill(&excerpt.to_ascii_lowercase());
    let location = diagnostic(excerpt);
    let mut hint = guide.to_owned();
    if let Some((row, col)) = location {
        route = "debug";
        hint=format!("Check the reported line {row}{} first. Trace the cause and verify with the smallest failing input.",if col==0 {String::new()} else {format!(", column {col}")});
    }
    if let Some(result) = excerpt
        .split_once("[[calc:")
        .and_then(|(_, s)| s.split_once("]]"))
        .and_then(|(expr, _)| exact::solve(expr.trim()))
    {
        route = "reason";
        hint=format!("Checked value of the first [[calc:…]] expression = {result}. Use it with the stated units.");
    }
    Plan {
        route,
        answer: None,
        hint,
        location,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decisions() {
        assert_eq!(plan("hi").route, "pass");
        assert!(plan("Rewrite this. Output only JSON.").hint.is_empty());
        assert!(plan("hi").hint.is_empty());
        assert_eq!(plan("Fix a Python function").route, "code");
        assert_eq!(plan("Compare these two options").route, "compare");
        assert_eq!(plan("Summarize the attached notes").route, "summary");
        assert!(plan("Explain [[calc: 18*7]] results").hint.contains("126"));
        assert_eq!(
            plan("error[E1234]\n --> src/lib.rs:19:8").location,
            Some((19, 8))
        );
        assert_eq!(plan("File \"x.py\", line 20, in f").location, Some((20, 0)));
        assert_eq!(plan("/json {bad}").location, Some((1, 2)));
        assert_eq!(plan(&"🦀".repeat(5000)).route, "pass");
    }
    #[test]
    fn ordering() {
        let solve = |s| plan(s).answer.unwrap();
        assert_eq!(solve("/order B<C,A<B"), "Only order → A → B → C");
        assert!(solve("/order A<C,B<C").starts_with("One valid"));
        assert!(solve("/order A<B,B<A").contains("cyclic"));
        assert!(plan("/order A<\nTASK: run").answer.is_none());
    }
}
