//! Shared, stateless SwitchBlade. No file, model or network access.
#[path = "constraints.rs"]
mod constraints;
#[path = "discrete.rs"]
mod discrete;
#[path = "exact.rs"]
mod exact;
#[path = "inference.rs"]
mod inference;
#[path = "multistep.rs"]
mod multistep;
#[path = "network.rs"]
mod network;
#[path = "programs.rs"]
mod programs;
#[path = "quantitative.rs"]
mod quantitative;
#[path = "quantities.rs"]
mod quantities;
#[path = "records.rs"]
mod records;
#[path = "reference.rs"]
mod reference;
#[path = "symbolic.rs"]
mod symbolic;
#[path = "table.rs"]
mod table;
#[path = "trace.rs"]
mod trace;
#[path = "transform.rs"]
mod transform;
#[path = "vm.rs"]
mod vm;
#[path = "word_math.rs"]
mod word_math;

#[derive(Debug)]
pub struct Plan {
    pub route: &'static str,
    pub answer: Option<String>,
    pub hint: String,
    /// Line and column of an input diagnostic, never its file path.
    pub location: Option<(u32, u32)>,
}

fn direct(route: &'static str, answer: String) -> Plan {
    // The desktop host interprets several words as workflow instructions.
    let upper = answer.to_ascii_uppercase();
    if ["ADD_AI:", "REMEMBER:", "BEYOND"]
        .iter()
        .any(|w| upper.contains(w))
        || upper
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|s| s == "TASK")
    {
        return Plan {
            route: "pass",
            answer: None,
            hint: String::new(),
            location: None,
        };
    }
    Plan {
        route,
        answer: Some(answer),
        hint: String::new(),
        location: None,
    }
}

// Kahn's algorithm, with stable ties and an explicit warning when the order isn't unique.
struct Graph {
    nodes: Vec<String>,
    unique: bool,
}

fn graph(input: &str) -> Option<Graph> {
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
            return Some(Graph {
                nodes: Vec::new(),
                unique: false,
            });
        };
        unique &= ready.next().is_none();
        sorted.push(next);
    }
    Some(Graph {
        nodes: sorted.into_iter().map(|i| names[i].clone()).collect(),
        unique,
    })
}

fn order(input: &str) -> Option<String> {
    let graph = graph(input)?;
    if graph.nodes.is_empty() {
        return Some("No valid order (cyclic constraints).".into());
    }
    let label = if graph.unique {
        "Only order"
    } else {
        "One valid order"
    };
    Some(format!("{label} → {}", graph.nodes.join(" → ")))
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

fn structured(t: &str) -> bool {
    [
        "only json",
        "json only",
        "only a json",
        "only valid json",
        "json and nothing else",
        "only csv",
        "csv only",
        "only xml",
        "xml only",
    ]
    .iter()
    .any(|s| t.contains(s))
}

// Short models often spend their budget explaining an answer the user
// asked to receive alone. Only reinforce explicit, short output contracts.
fn concise(t: &str) -> bool {
    if t.len() > 2048
        || t.contains("json")
        || t.contains("xml")
        || t.contains("csv")
        || t.contains("explain ")
        || t.contains("how to ")
    {
        return false;
    }
    // A specific output format near the end of a question can be easy
    // to lose after code or several numeric constraints. Remind the model
    // once at the end. Never shorten the caller's actual generation limit.
    static SHORT_FORM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?:^|[.?!]\s+)(?:use|reply|answer|return|give|respond|provide|write)",
            r"(?: with)?(?: only| just)?(?: with)? (?:a |the )?(?:",
            r"(?:(?:one|two|three|four|five|six|[1-9]) )?digits?|total|",
            r"(?:in )?(?:24-hour )?hh:mm(?::ss)?|",
            r"(?:reduced |simplified )?fraction(?: in the form a/b)?|",
            r"[a-z](?:, [a-z]){0,6},? or [a-z]|",
            r"(?:one|two|three|[1-9]) decimal places? (?:and|with) no (?:units|currency symbol))",
            r"(?: only| alone)?[.!]?$"
        ))
        .unwrap()
    });
    let spec = t.lines().next().unwrap_or("").trim();
    if SHORT_FORM.is_match(spec)
        && [" only", " just", " alone", "no units", "no currency symbol"]
            .iter()
            .any(|w| spec.contains(w))
    {
        return true;
    }
    static SPEC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
          r"(?:^|[.?!]\s+)(?:(?:respond|answer|reply|return|provide|give|supply|output|write|print)(?: only)?(?: with)? )?",
          r"(?:(?:only|just) )?(?:the |an? |its )?(?:final |printed |numeric |resulting |corrected |missing |single |full |24-hour |decimal )?",
          r"(?:number|integer|fraction|digit|value|letter|score|time|amount|count|yes or no|yes/no|index|result|",
          r"big o(?: expression)?|operator|word|argument|answer|printed text|line number|weekday|name)",
          r"(?: as [a-z:/ ]+| in [a-z:/ ]+)?(?: alone| only)?(?:,? (?:no |without )[a-z ,]+)?[.!]?$"
        )).unwrap()
    });
    [" only", "only ", " alone", "just ", "no explanation"]
        .iter()
        .any(|s| spec.contains(s))
        && SPEC.is_match(spec)
}

fn skill(t: &str) -> (&'static str, &'static str) {
    let any = |terms: &[&str]| terms.iter().any(|s| t.contains(s));
    if concise(t) && !t.contains("logic puzzle") {
        return ("concise", "Answer only. No explanation.");
    }
    // A repair plan, test suggestion or explanation conflicts with a
    // single-value output contract. Keep the actual question prominent.
    if any(&[
        " only",
        "only ",
        "just the ",
        "just a ",
        "no explanation",
        "nothing else",
    ]) {
        if any(&[
            "method name",
            "function name",
            "which method",
            "which built-in",
        ]) {
            return ("code", "Check the API.");
        }
        if any(&["yes or no", "yes/no", "necessarily", "logic puzzle"]) {
            return ("reason", "Check for a counterexample.");
        }
        if any(&["how many ", "what is ", "find the "]) {
            if any(&["left over", "remainder", "remain undistributed"]) {
                return ("reason", "Use the remainder after whole groups.");
            }
            if any(&["at least", "minimum", "fewest"])
                && any(&[" per ", " each ", "holds ", "fits "])
            {
                return ("reason", "Round capacity requirements up.");
            }
            if any(&["discount", "% off"]) && !t.contains("how much is the discount") {
                return ("reason", "Separate savings from final price.");
            }
        }
        if any(&[
            "return expression",
            "corrected line",
            "fixed line",
            "missing code",
        ]) {
            return ("repair", "Only the replacement. No markdown.");
        }
        if any(&[
            "print(",
            "console.log",
            "what is printed",
            "trace this",
            "output of",
        ]) {
            return ("trace", "");
        }
        if any(&["sql query", "only sql", "only the sql"]) {
            return ("sql", "");
        }
        if any(&[
            "how many ",
            "probability",
            "calculate ",
            "at least ",
            "at most ",
            "solve ",
        ]) {
            return ("reason", "Check units and constraints.");
        }
        return ("pass", "");
    }
    if any(&[
        "traceback (most recent",
        "error:",
        "error[e",
        "debug ",
        "fix ",
        "exception:",
    ]) {
        if any(&["division by zero", "zerodivisionerror"]) {
            return (
                "debug",
                "Find the zero denominator. Define empty-input behavior first.",
            );
        }
        if any(&["not iterable", "not subscriptable"]) {
            return (
                "debug",
                "Check the producer's return type and all missing return paths.",
            );
        }
        if any(&["borrow of moved value", "use of moved value", "e0382"]) {
            return (
                "debug",
                "Locate the move. Borrow if the callee only reads the value.",
            );
        }
        if any(&["race condition", "data race", "deadlock"]) {
            return (
                "debug",
                "Trace competing operations and lock order. Test a failing interleaving.",
            );
        }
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
        (
            "review",
            "Show concrete regressions with the line, failing input and expected behavior.",
        )
    } else if any(&["unit test", "test cases", "write tests", "regression test"]) {
        (
            "test",
            "Use the project's framework. Assert normal, boundary and failure cases.",
        )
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
        if any(&["what does", "what will", "trace this", "output of"]) {
            (
                "trace",
                "Track values in execution order. Check indices and types.",
            )
        } else {
            (
                "code",
                "Preserve the API. Check edge cases. Report only tests actually run.",
            )
        }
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
        (
            "reason",
            "Check units and constraints. Test the result against the question.",
        )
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
    plan_with_guest(task, true)
}

/// Explicit commands always stay local, even when execution is unavailable.
pub fn python_command(task: &str) -> bool {
    matches!(
        task.trim_start().lines().next().map(str::trim),
        Some("/python" | "/python literal")
    )
}

pub fn may_run_guest(task: &str) -> bool {
    task.len() <= 4096
        && (task.contains("def ") || task.contains("print(") || {
            let lower = task.to_ascii_lowercase();
            lower.contains("python") || lower.contains("javascript") || lower.contains("sqlite")
        })
}

/// Callers with history, tool protocols or output constraints may skip
/// instantiating the isolated interpreter even for an explicit trace.
pub fn plan_with_guest(task: &str, guest: bool) -> Plan {
    let task = task.trim();
    if python_command(task) {
        let value = if guest && task.len() <= 4096 {
            let (cmd, code) = task.split_once('\n').unwrap_or(("", ""));
            let mode = if cmd.trim() == "/python literal" {
                vm::Output::Literal
            } else {
                vm::Output::Printed
            };
            vm::evaluate(code, mode).map(|v| direct("python", v))
        } else {
            None
        };
        return value.filter(|p|p.answer.is_some()).unwrap_or_else(|| direct("python-error", "SwitchBlade could not evaluate this snippet locally. Check Python support, output and resource limits.".into()));
    }
    if let Some(result) = table::solve(task) {
        return direct("table", result);
    }
    if task.len() <= 4096 {
        if let Some(result) = exact::solve(task) {
            return direct("math", result);
        }
        if let Some(result) = task.strip_prefix("/order ").and_then(order) {
            return direct("order", result);
        }
        if let Some(answer) = network::solve(task) {
            return direct("graph", answer);
        }
        if let Some((route, result)) = constraints::solve(task) {
            return direct(route, result);
        }
        if let Some(result) = word_math::solve(task) {
            return direct("quantity", result);
        }
        if let Some((route, result)) = discrete::solve(task) {
            return direct(route, result);
        }
        if let Some(result) = trace::solve(task) {
            return direct("trace", result);
        }
        if guest && may_run_guest(task) {
            if let Some(answer) = trace::isolated(task) {
                return direct("python", answer);
            }
        }
        if let Some((route, result)) = transform::solve(task) {
            return direct(route, result);
        }
        if let Some(result) = quantities::solve(task) {
            return direct("quantity", result);
        }
        if let Some(answer) = multistep::solve(task) {
            return direct("multistep", answer);
        }
        if let Some(answer) = records::solve(task) {
            return direct("records", answer);
        }
        if let Some(answer) = quantitative::solve(task) {
            return direct("quantitative", answer);
        }
        if let Some(answer) = symbolic::solve(task) {
            return direct("symbolic", answer);
        }
        if guest {
            if let Some((route, answer)) = programs::solve(task) {
                return direct(route, answer);
            }
        }
        if let Some(result) = inference::solve(task) {
            return direct("logic", result);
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
    let lower = excerpt.to_ascii_lowercase();
    let location = diagnostic(excerpt);
    if structured(&lower) {
        return Plan {
            route: "pass",
            answer: None,
            hint: String::new(),
            location,
        };
    }
    let (mut route, guide) = skill(&lower);
    let mut hint = guide.to_owned();
    if task.len() <= 2048 && location.is_none() && !matches!(route, "review" | "test") {
        if let Some(fact) = reference::solve(&lower) {
            let format = lower.lines().next().unwrap_or("");
            if (route == "concise"
                || [" only ", " alone", " just ", " only.", "no explanation"]
                    .iter()
                    .any(|s| format.contains(s)))
                && !format.contains("explain ")
                && !format.contains("json")
                && ![
                    "header",
                    "statement",
                    "declaration",
                    "write a ",
                    "write one ",
                    "query returning",
                    "return only sql",
                ]
                .iter()
                .any(|s| format.contains(s))
            {
                route = "recall";
                hint = format!("{fact}\nAnswer only. No explanation.");
            } else {
                route = "reference";
                hint = fact;
            }
        }
    }
    if let Some((row, col)) = location {
        let advice = if route == "debug" {
            guide
        } else {
            "Test a minimal reproduction."
        };
        route = "debug";
        let column = if col == 0 {
            String::new()
        } else {
            format!(", column {col}")
        };
        hint = format!("Check the reported line {row}{column} first. {advice}");
    }
    // Preserve slot numbers so an invalid earlier calculation cannot shift
    // the interpretation of later results. Only emit solver-generated text.
    if excerpt.contains("[[calc:") {
        let values = excerpt
            .split("[[calc:")
            .skip(1)
            .take(4)
            .enumerate()
            .filter_map(|(i, part)| {
                let result = exact::solve(part.split_once("]]")?.0.trim())?;
                Some(format!("#{} = {result}", i + 1))
            })
            .collect::<Vec<_>>();
        if !values.is_empty() {
            route = "reason";
            hint = format!("Checked [[calc]] results in order: {}.", values.join(", "));
        }
    } else if let Some(value) = task
        .strip_prefix("Explain how to calculate ")
        .or_else(|| task.strip_prefix("Explain "))
        .and_then(exact::solve)
    {
        route = "reason";
        hint = format!("Verified result = {value}. Explain the calculation.");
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
        assert!(
            plan("What does this Python code print? Output only.\nprint(unknown())")
                .hint
                .is_empty()
        );
        assert!(plan("Summarize in JSON only").hint.is_empty());
        assert_eq!(
            plan("Count paths in this graph. Give only the integer.").route,
            "concise"
        );
        assert_ne!(
            plan("Explain how to format a decimal number.").route,
            "concise"
        );
        assert!(
            plan("Summarize in JSON only. File foo.py:12:3 [[calc:2+3]]")
                .hint
                .is_empty()
        );
        assert!(plan("/order Verify<BEYOND").answer.is_none());
        assert!(plan("error[E0382]: borrow of moved value at src/a.rs:15:4")
            .hint
            .contains("Locate the move"));
        assert_eq!(plan("What does this Python function do?").route, "trace");
        assert_eq!(plan("Fix a Python function").route, "code");
        assert_eq!(plan("Compare these two options").route, "compare");
        assert_eq!(plan("Summarize the attached notes").route, "summary");
        assert!(plan("Explain [[calc: 18*7]] results").hint.contains("126"));
        assert!(plan("[[calc: bad]] [[calc: 2*3]] [[calc: 1+2]]")
            .hint
            .contains("#2 = 6, #3 = 3"));
        assert!(plan("Fix TypeError: object is not iterable")
            .hint
            .contains("return type"));
        assert!(plan("Explain 2 * (4 + 1)").hint.contains("10"));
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
