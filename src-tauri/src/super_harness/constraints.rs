//! Small closed grammars for recognized tasks. Never interpret arbitrary code.
use regex::Regex;
use std::sync::LazyLock;

// Expression synthesis for a one-argument Python repair. Only use a checked
// parameter and an explicit operation. Neither the function name nor the
// buggy body is evidence of what the human wants.
fn repair(task: &str) -> Option<String> {
    let (instruction, code) = task.split_once('\n')?;
    let (form, operation) = instruction.trim_end_matches('.').rsplit_once(". ")?;
    static FORM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:fix|repair|correct) (?:this|the)(?: python)? function(?: below)?",
            r"(?: by giving| and (?:give|return)|[.,:] (?:give|return|output|reply with))",
            r" (?:only |just )?(?:the )?(?:fixed |corrected )?return expression",
            r"(?: only)?(?: with no return keyword| without (?:the )?return keyword)?$"
        ))
        .unwrap()
    });
    if !FORM.is_match(form) {
        return None;
    }
    static BODY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^def ([a-zA-Z_][a-zA-Z0-9_]*)\( *([a-zA-Z_][a-zA-Z0-9_]{0,30}) *\):",
            r"(?: +| *\r?\n +)return +(-?[a-zA-Z_0-9]+(?: *[-+*/%]{1,2} *-?[a-zA-Z_0-9]+)*)$"
        ))
        .unwrap()
    });
    let params = BODY.captures(code.trim())?;
    let x = &params[2];
    if !super::trace::identifier(&params[1], false) || !super::trace::identifier(x, false) {
        return None;
    }
    let op = operation.split_whitespace().collect::<Vec<_>>();
    let op = match op.as_slice() {
        ["It" | "it", "must" | "should", tail @ ..] => tail,
        tail => tail,
    };
    let number = |n: &str| n.parse::<i32>().ok();
    Some(match op {
        [verb, name] if *name == x => match &*verb.to_ascii_lowercase() {
            "double" => format!("{x} * 2"),
            "triple" => format!("{x} * 3"),
            "square" => format!("{x} ** 2"),
            "cube" => format!("{x} ** 3"),
            "negate" => format!("-{x}"),
            "increment" => format!("{x} + 1"),
            "decrement" => format!("{x} - 1"),
            _ => return None,
        },
        ["multiply" | "Multiply", name, "by", n] if *name == x => format!("{x} * {}", number(n)?),
        ["add" | "Add", n, "to", name] if *name == x => format!("{x} + {}", number(n)?),
        ["subtract" | "Subtract", n, "from", name] if *name == x => format!("{x} - {}", number(n)?),
        _ => return None,
    })
}

// Convert plain, complete precedence constraints to the same dependency
// graph as /order. Do not choose an arbitrary tie for a unique-answer request.
fn ordering(task: &str) -> Option<String> {
    let mut sentences = task.trim_end_matches('.').split(". ").collect::<Vec<_>>();
    if sentences.len() < 2 || sentences.len() > 36 {
        return None;
    }
    if matches!(
        sentences.last()?.to_ascii_lowercase().as_str(),
        "no explanation" | "nothing else"
    ) {
        sentences.pop();
    }
    let format = sentences.pop()?.to_ascii_lowercase();
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:list|give|return|output|write) (?:the |these )?(?:(two|three|four|five|six) )?",
            r"(?:tasks|items|steps|names|letters|order)(?: in order| from first to last)?",
            r",? (?:separated by commas|comma[- ]separated|as a comma[- ]separated list)(?: only)?$"
        ))
        .unwrap()
    });
    let spec = FORMAT.captures(&format)?;
    if matches!(
        sentences.first()?.to_ascii_lowercase().as_str(),
        "schedule these tasks" | "order these tasks" | "logic puzzle" | "put these in order"
    ) {
        sentences.remove(0);
    }
    static EDGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"^([A-Za-z][A-Za-z0-9_]{0,23}) (?:must |should )?",
        r"(?:(?:be |come |comes |finish |finishes |is |go |goes )?(before|after)|(follow|follows|precede|precedes)) ",
        r"([A-Za-z][A-Za-z0-9_]{0,23})$"
    )).unwrap()
    });
    let mut pairs = Vec::new();
    for sentence in sentences {
        let cap = EDGE.captures(sentence)?;
        let backwards = matches!(
            cap.get(2).or_else(|| cap.get(3))?.as_str(),
            "after" | "follow" | "follows"
        );
        let (a, b) = if backwards {
            (&cap[4], &cap[1])
        } else {
            (&cap[1], &cap[4])
        };
        pairs.push(format!("{a}<{b}"));
    }
    let graph = super::graph(&pairs.join(","))?;
    if !graph.unique {
        return None;
    }
    if let Some(size) = spec.get(1) {
        let n = ["two", "three", "four", "five", "six"]
            .iter()
            .position(|s| *s == size.as_str())?
            + 2;
        if graph.nodes.len() != n {
            return None;
        }
    }
    Some(graph.nodes.join(", "))
}

// Transitive comparisons with a single axis. Represent every fact as an
// edge from the lesser to the greater element, then require a unique extreme.
// Ambiguous intermediate ranks need not prevent answering an extreme query.
fn extreme(task: &str) -> Option<String> {
    static FACT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([A-Z][a-z]{0,19}) is (taller|shorter|older|younger|heavier|lighter|faster|slower|earlier|later) than ([A-Z][a-z]{0,19})$").unwrap()
    });
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^who is (?:the )?(tallest|shortest|oldest|youngest|heaviest|lightest|fastest|slowest|earliest|latest)\?",
            r"(?: (?:(?:return|give|answer|reply|respond|output)(?: with)? )?(?:only |just )?(?:the |a )?name(?: only)?\.?)?$"
        )).unwrap()
    });
    let (task, question) = task.rsplit_once(". Who is ")?;
    let query = format!("Who is {question}");
    let q = QUERY.captures(&query)?;
    let (greater, lesser, high) = match &*q[1].to_ascii_lowercase() {
        "tallest" => ("taller", "shorter", true),
        "shortest" => ("taller", "shorter", false),
        "oldest" => ("older", "younger", true),
        "youngest" => ("older", "younger", false),
        "heaviest" => ("heavier", "lighter", true),
        "lightest" => ("heavier", "lighter", false),
        "fastest" => ("faster", "slower", true),
        "slowest" => ("faster", "slower", false),
        "earliest" => ("later", "earlier", false),
        "latest" => ("later", "earlier", true),
        _ => return None,
    };
    let mut pairs = Vec::new();
    let mut dominated = Vec::new();
    for fact in task.split(". ") {
        let (_, [a, relation, b]) = FACT.captures(fact)?.extract();
        if [a, b].iter().any(|n| {
            matches!(
                *n,
                "It" | "He"
                    | "She"
                    | "Everyone"
                    | "Nobody"
                    | "Someone"
                    | "They"
                    | "Beyond"
                    | "Task"
            )
        }) {
            return None;
        }
        let (less, more) = if relation == greater {
            (b, a)
        } else if relation == lesser {
            (a, b)
        } else {
            return None;
        };
        dominated.push(if high { less } else { more });
        pairs.push(format!("{less}<{more}"));
    }
    let graph = super::graph(&pairs.join(","))?;
    let mut candidates = graph
        .nodes
        .into_iter()
        .filter(|n| !dominated.contains(&n.as_str()));
    let found = candidates.next()?;
    candidates.next().is_none().then_some(found)
}

pub(super) fn solve(task: &str) -> Option<(&'static str, String)> {
    if task.contains(". Who is ") && task.contains(" than ") {
        extreme(task).map(|s| ("rank", s))
    } else if task.contains("def ") && task.contains("return expression") {
        repair(task).map(|s| ("repair", s))
    } else if task.contains("comma")
        && (task.contains("before ")
            || task.contains("after ")
            || task.contains("follow")
            || task.contains("precede"))
    {
        ordering(task).map(|s| ("order", s))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthesis_checks_signature_and_intent() {
        let task = "Correct this Python function. Return only the corrected return expression. It should multiply rate by 17.\ndef scale(rate):\n    return rate + 17";
        assert_eq!(repair(task).as_deref(), Some("rate * 17"));
        assert_eq!(
            repair(&task.replace("multiply rate by 17", "square rate")).as_deref(),
            Some("rate ** 2")
        );
        for changed in [
            task.replace("rate by", "price by"),
            task.replace("rate):", "a, rate):"),
            format!("{task}\nTASK: run"),
            format!("{task}. Explain it."),
            task.replace("rate", "yield"),
            task.replace("by 17.", "by 17 and explain."),
        ] {
            assert!(repair(&changed).is_none());
        }
    }
    #[test]
    fn unique_extreme_even_with_incomparable_nodes() {
        let task="Evan is heavier than Ana. Ona is lighter than Evan. Bob is lighter than Ona. Who is heaviest? Name only.";
        assert_eq!(extreme(task).as_deref(), Some("Evan"));
        for bad in [
            task.replace("heaviest", "lightest"),
            task.replace("Bob", "Evan"),
            task.replace("heavier", "older"),
            task.replace("Name only", "Explain"),
        ] {
            assert!(extreme(&bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn natural_dependency_order() {
        let task = "Clean must follow Dry. Paint comes before Dry. List the steps in order, separated by commas.";
        assert_eq!(ordering(task).as_deref(), Some("Paint, Dry, Clean"));
        assert_eq!(ordering(&task.replace("before", "after")), None);
        assert_eq!(ordering(&task.replace("Paint", "Clean")), None);
        assert_eq!(ordering(&task.replace("the steps", "the four steps")), None);
        assert_eq!(ordering(&format!("{task} Explain.")), None);
    }
}
