//! A closed expression grammar for short, output-only code questions.
//! Unsupported syntax, types or formatting requests fall through to the model.
use regex::Regex;
use std::{cell::Cell, rc::Rc, sync::LazyLock};

const MAX_ITEMS: usize = 256;
const MAX_DEPTH: u8 = 24;

#[derive(Clone, Copy)]
enum Goal<'a> {
    Printed,
    Variable(&'a str),
    Expression,
    Call(&'a str, &'a str),
}

// Language labels may occur in a heading, question, or fence. Conflicting
// labels must not silently change the language of an otherwise valid snippet.
#[derive(Default)]
struct Language(Option<bool>);

impl Language {
    fn declare(&mut self, label: &str) -> Option<()> {
        let js = match label.trim().to_ascii_lowercase().as_str() {
            "python" | "python3" | "python 3" | "py" => false,
            "javascript" | "js" => true,
            _ => return None,
        };
        if self.0.replace(js).is_some_and(|prev| prev != js) {
            return None;
        }
        Some(())
    }

    fn heading<'a>(&mut self, text: &'a str) -> Option<&'a str> {
        static HEADING: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?ix-u)^(?:(?:in|using)\s+)?(python(?:\x20?3)?|javascript|py|js)\b
            (?:\x20+(?:code|question|snippet|program|trace|exercise))?
            (?:\s*[:,]|[.\-]\s+|[\x20\t]*\r?\n)\s*",
            )
            .unwrap()
        });
        if let Some(m) = HEADING.captures(text) {
            self.declare(&m[1])?;
            Some(&text[m.get(0)?.end()..])
        } else {
            Some(text)
        }
    }
}

// A reference to the entire program can qualify a final value. A reference
// to a particular operation or iteration cannot (even if the code parses).
fn whole_program(words: &[&str]) -> bool {
    matches!(
        words,
        ["code" | "program" | "snippet" | "script" | "statements" | "lines"]
            | [
                "code" | "program" | "snippet" | "script",
                "runs" | "executes" | "finishes"
            ]
            | ["execution"]
            | ["end"]
            | ["end", "of", "program" | "code" | "snippet"]
    )
}

fn question<'a>(text: &'a str, language: &mut Language) -> Option<Goal<'a>> {
    let text = text.trim_end_matches(['?', '.', ':']).trim();
    let lower = text.to_ascii_lowercase();
    let mut words = Vec::new();
    for word in lower.split_ascii_whitespace() {
        match word.trim_end_matches(',') {
            "python" | "javascript" | "js" | "py" | "python3" => {
                language.declare(word.trim_end_matches(','))?
            }
            "3" if lower.contains("python 3") => (),
            "this" | "that" | "the" | "following" | "these" | "a" | "an" | "exact" | "single" => (),
            w => words.push(w),
        }
    }
    let mut words = words.as_slice();
    let mut text = text;
    if lower.starts_with("after ") {
        let (_, query) = text.split_once(',')?;
        let at = words.iter().position(|w| matches!(*w, "what" | "which"))?;
        let scope = &words[1..at];
        if !whole_program(scope)
            && !(language.0.is_some() && matches!(scope, ["runs" | "executes"]))
        {
            return None;
        }
        words = &words[at..];
        text = query.trim_start();
    }

    // Preserve case in identifiers and literals, even in an all-caps question.
    static CALL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix-u)^what\s+(?:does|will)\s+
        (?:(?:(?:this|the|following|python3?|javascript|js)\s+)*function\s+return\s+for\s+)?
        `?([a-z_]\w*)\s*\(((?u:[^\r\n]*))\)`?(?:\s+return)?$",
        )
        .unwrap()
    });
    if let Some(c) = CALL.captures(text) {
        if !lower.ends_with(" return") && !lower.contains(" return for ") {
            return None;
        }
        return Some(Goal::Call(c.get(1)?.as_str(), c.get(2)?.as_str()));
    }
    static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix-u)^(?:what\s+(?:is|will\s+be)|determine|find|predict|give|report)\s+
        (?:the\s+)?(?:(?:javascript|js|python3?)\s+)?(?:final\s+)?
        (?:(?:value|contents?)\s+of\s+(?:the\s+)?(?:variable\s+)?)?
        `?([a-z_]\w*)`?(?:\s+(after|in|at)\s+([\x20-\x7e\t]+))?$",
        )
        .unwrap()
    });
    if let Some(c) = VARIABLE.captures(text) {
        let name = c.get(1)?.as_str();
        if !matches!(
            name.to_ascii_lowercase().as_str(),
            "output" | "printed" | "logged" | "result" | "value"
        ) || lower.contains(" of ")
        {
            if let Some(prep) = c.get(2) {
                let tail = &words[words
                    .iter()
                    .position(|w| w.eq_ignore_ascii_case(prep.as_str()))?
                    + 1..];
                if !whole_program(tail)
                    && !(prep.as_str().eq_ignore_ascii_case("in")
                        && (tail.is_empty() || tail == ["loop"]))
                {
                    return None;
                }
            }
            return Some(Goal::Variable(name));
        }
    }
    match words {
        ["evaluate" | "trace" | "compute", "expression" | "call"] => return Some(Goal::Expression),
        ["what", "does" | "will", "expression" | "call", "evaluate", "to"] => {
            return Some(Goal::Expression)
        }
        _ => (),
    }

    // Match the action and subject separately, so a type, language or
    // descriptive noun can vary without admitting unrelated instructions.
    let subject = |s: &[&str]| {
        matches!(
            s,
            [] | ["code"
                | "snippet"
                | "program"
                | "function"
                | "script"
                | "loop"
                | "expression"
                | "slice"
                | "statement"
                | "line"
                | "comprehension"
                | "console"]
                | ["last" | "final", "line" | "statement"]
                | ["code", "snippet" | "block"]
                | [
                    "list" | "array" | "string",
                    "slice" | "comprehension" | "operation"
                ]
        )
    };
    let words = match words {
        ["what" | "which", "integer" | "number" | "value" | "word" | "text" | "string" | "letters" | "name"
        | "output", rest @ ..]
            if !rest.is_empty() =>
        {
            rest
        }
        ["what" | "which", rest @ ..] => rest,
        _ => words,
    };
    let (action, context) = match words {
        ["does" | "will", context @ .., action @ ("print" | "log" | "output" | "display")] => {
            (*action, context)
        }
        ["is" | "gets" | "predict" | "give" | "find" | "determine" | "trace" | "provide", rest @ ..]
        | ["will", "be", rest @ ..] => {
            let rest = rest.strip_prefix(&["final"]).unwrap_or(rest);
            let [action @ ("printed" | "logged" | "output" | "result" | "displayed"), tail @ ..] =
                rest
            else {
                return None;
            };
            let tail = match tail {
                ["integer" | "number" | "text" | "string" | "value" | "output", rest @ ..]
                    if *action == "printed" =>
                {
                    rest
                }
                _ => tail,
            };
            let context = match tail {
                [] => tail,
                ["by" | "of" | "from" | "in" | "for" | "to", rest @ ..] => rest,
                _ => return None,
            };
            (*action, context)
        }
        ["appears", "in", "console"] => ("logged", &words[2..]),
        _ => return None,
    };
    if !subject(context) {
        return None;
    }
    if matches!(action, "log" | "logged") {
        language.declare("js")?;
    }
    Some(Goal::Printed)
}

// Recognize an explicit answer contract independently of the program.
pub(super) fn solve(task: &str) -> Option<String> {
    interpret(task, false)
}

pub(super) fn isolated(task: &str) -> Option<String> {
    if let Some(value) = interpret(task, true) {
        return Some(value);
    }
    if let Some(value) = described_python(task) {
        return Some(value);
    }
    // A plain "What does ... return?" paired with a single code block
    // also specifies a target. Do not rewrite additional instructions.
    if !task.contains("only") && task.lines().next()?.trim_end().ends_with('?') {
        return interpret(&format!("{task}\nAnswer only."), true);
    }
    None
}

fn interpret(task: &str, guest: bool) -> Option<String> {
    if task.len() > 4096
        || (!guest && !task.is_ascii())
        || task.replace("\r\n", "\n").contains('\r')
        || task
            .bytes()
            .any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\n' | b'\t'))
    {
        return None;
    }
    static ONLY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?ix-u)(?:^|\s+)(?:(?:reply|answer|respond|return|give|provide|supply|write|report|output)(?:\s+with)?\s+)?
        (?:
          (?:(just|only)\s+(?:with\s+)?)?(?:(?:the|a|an|that|its)\s+)?
          (?:(?:exact|single|final|printed|resulting|numeric|decimal|json|console)\s+)*
          (output|result|answer|value|number|integer|word|string|text|boolean|list|array|letters|name|count|digits|stdout|(?:python\s+)?literal|repr)
          (?:\s+of\s+`?([a-z_]\w*)`?)?
          (?:\s+(?:printed|as\s+(?:(?:a|an)\s+)?(?:json(?:\s+array)?|integer|number|string)))?
          (?:\s+(only|alone))?
          (?:,?\s+((?:without|no)\s+(?:explanation|commentary|quotation\s+marks|quotes)))?
          |(?:no|omit)\s+(?:quotes|explanation|commentary)(?:\s+(?:or|and)\s+(?:quotes|commentary|explanation))?
        )(?:[.!:](?:\s+|$)|\r?\n|$)"
    ).unwrap()
    });
    let instruction = ONLY.captures_iter(task).find(|c| {
        c.get(2).is_none() || c.get(1).is_some() || c.get(4).is_some() || c.get(5).is_some()
    })?;
    let full = instruction.get(0)?;
    let format = full.as_str().to_ascii_lowercase();
    let head = task[..full.start()].trim();
    let tail = task[full.end()..].trim();
    let request = match (head, tail) {
        ("", _) => tail.to_owned(),
        (_, "") => head.to_owned(),
        _ if head.ends_with(['?', ':', '.']) => format!("{head}\n{tail}"),
        _ if head.ends_with(" and") => format!("{}.\n{tail}", head.strip_suffix(" and")?),
        _ => return None,
    };
    let mut language = Language::default();
    let mut code = language.heading(request.trim())?;
    let mut header = "";
    let mut goal = None;
    let first = code.lines().next()?;
    // Questions can follow a fenced program or precede it on the same line.
    // Only peel off complete, recognized clauses. Leave code punctuation
    // (including ternaries, slices and method calls) intact.
    let before = first
        .rfind('?')
        .or_else(|| first.find(':'))
        .map(|i| code.split_at(i + 1))
        .or_else(|| code.split_once('\n'));
    let after = code.rsplit_once('\n').map(|(program, q)| (q, program));
    for (q, body) in [before, after].into_iter().flatten() {
        if body.trim().is_empty() {
            continue;
        }
        let mut candidate = Language(language.0);
        if let Some(g) = question(q.trim(), &mut candidate) {
            language = candidate;
            goal = Some(g);
            header = q;
            code = body.trim();
            break;
        }
    }
    static INLINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?ix-u)^what\s+(?:(?:does|will)\s+([\x20-\x7e\t]+)\s+(print|output|log|evaluate\s+to)|is\s+(?:the\s+output\s+of\s+([\x20-\x7e\t]+)|(`[\x20-\x5f\x61-\x7e\t]+`)))\?$"
    ).unwrap()
    });
    if goal.is_none() {
        if let Some(q) = INLINE.captures(code) {
            let action = q.get(2).map(|m| m.as_str().to_ascii_lowercase());
            if action.as_deref() == Some("log") {
                language.declare("js")?;
            }
            goal = Some(
                if q.get(4).is_some()
                    || action.as_deref().is_some_and(|s| s.starts_with("evaluate"))
                {
                    Goal::Expression
                } else {
                    Goal::Printed
                },
            );
            code = q.get(1).or_else(|| q.get(3)).or_else(|| q.get(4))?.as_str();
        }
    }
    if let Some(target) = instruction.get(3) {
        if !instruction[2].eq_ignore_ascii_case("value")
            || goal.is_some() && !matches!(goal, Some(Goal::Variable(v)) if v == target.as_str())
        {
            return None;
        }
        goal = Some(Goal::Variable(target.as_str()));
    }
    let goal = goal.unwrap_or(Goal::Printed);
    code = language.heading(code)?;
    if let Some(fence) = code.strip_prefix("```") {
        let (label, body) = fence.split_once('\n')?;
        if !label.trim().is_empty() {
            language.declare(label)?;
        }
        code = body.strip_suffix("```")?.trim();
    } else if let Some(inline) = code.strip_prefix('`') {
        code = inline.strip_suffix('`')?;
    }
    let js = language.0.unwrap_or_else(|| {
        ["function ", "console.", "const ", "let ", "var "]
            .iter()
            .any(|p| code.starts_with(p))
    });
    let requested = instruction.get(2).map(|m| m.as_str().to_ascii_lowercase());
    let description = header.to_ascii_lowercase();
    if guest {
        if js || language.0 != Some(false) && !code.starts_with("def ") && !code.contains("print(")
        {
            return None;
        }
        return run_guest(code, goal, &format, &description, requested.as_deref());
    }
    if format.contains("literal") || format.contains("repr") {
        return None;
    }
    let value = match goal {
        Goal::Call(name, args) => function(code, js, name, args)?,
        _ => program(code, js, goal)?,
    };
    if ((format.contains("numeric")
        || matches!(
            requested.as_deref(),
            Some("integer" | "number" | "count" | "digits")
        )
        || format.contains("as an integer")
        || format.contains("as a number")
        || description.contains(" integer ")
        || description.contains(" number "))
        && !matches!(value, Value::Int(_)))
        || ((matches!(
            requested.as_deref(),
            Some("word" | "string" | "text" | "letters" | "name")
        ) || format.contains("as a string")
            || description.contains(" word ")
            || description.contains(" string "))
            && !matches!(value, Value::Text(_)))
        || (requested.as_deref() == Some("boolean") && !matches!(value, Value::Bool(_)))
        || ((matches!(requested.as_deref(), Some("list" | "array"))
            || format.contains("json array"))
            && !matches!(value, Value::Seq(Kind::List, _)))
    {
        return None;
    }
    let json = format.contains("json");
    let answer = match value {
        Value::Int(n) => n.to_string(),
        Value::Bool(b) if js || json => b.to_string(),
        Value::Bool(b) => if b { "True" } else { "False" }.into(),
        Value::Text(s) if s.len() <= 64 && !s.is_empty() && s.trim() == s => {
            if (format.contains("word")
                || description.contains(" word ")
                || format.contains("letters"))
                && !s.chars().all(|c| c.is_ascii_alphabetic())
            {
                return None;
            }
            if json {
                serde_json::to_string(&s).ok()?
            } else {
                s
            }
        }
        Value::Seq(Kind::List, items) if items.len() <= 32 && (!js || json) => {
            let values = items
                .iter()
                .map(|item| match item {
                    Value::Int(n) => Some(n.to_string()),
                    Value::Text(s) if json => serde_json::to_string(s).ok(),
                    Value::Text(s) => Some(format!("'{s}'")),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            format!("[{}]", values.join(", "))
        }
        _ => return None,
    };
    let upper = answer.to_ascii_uppercase();
    (answer.len() <= 256 && !upper.contains("BEYOND") && !upper.contains("TASK")).then_some(answer)
}

fn function(code: &str, js: bool, name: &str, args: &str) -> Option<Value> {
    static JS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?s)^function\s+([a-zA-Z_]\w*)\s*\(([^()]*)\)\s*\{\s*return\b[ \t]*([^\r\n\s;{}][^;{}]*);?\s*\}$"
    ).unwrap()
    });
    static PY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^def[ \t]+([a-zA-Z_]\w*)[ \t]*\(([^()]*)\)[ \t]*:[ \t]*(?:\r?\n[ \t]+)?return\b[ \t]*(.+)$"
    ).unwrap()
    });
    let def = if js { &JS } else { &PY }.captures(code)?;
    if name != &def[1] || !identifier(name, js) {
        return None;
    }
    let mut env = Env::new(js);
    // Evaluate all actual arguments in the caller's scope before binding
    // any parameters. Nested calls, lists and commas in literals stay intact.
    let input = format!("{args})");
    let tokens = tokenize(&input)?;
    let mut parser = Parser {
        tokens: &tokens,
        env: &env,
    };
    let mut args = parser.arguments(")", MAX_DEPTH)?.into_iter();
    if !parser.tokens.is_empty() {
        return None;
    }
    for param in def[2].trim().split_terminator(',').map(str::trim) {
        if !identifier(param, js) || env.vars.len() >= 8 || env.get(param).is_some() {
            return None;
        }
        env.bind(param, args.next()?, false)?;
    }
    if args.next().is_some() {
        return None;
    }
    env.eval(&tokenize(&def[3])?, MAX_DEPTH)
}

// Avoid language keywords and shadowed builtins.
pub(super) fn identifier(name: &str, js: bool) -> bool {
    const PY: &str = "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield __debug__ print len sum sorted set min max range list abs int str";
    const JS: &str = "console arguments eval await break case catch class const continue debugger default delete do else enum export extends false finally for function if implements import in instanceof interface let new null package private protected public return static super switch this throw true try typeof var void while with yield";
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !(if js { JS } else { PY })
            .split_whitespace()
            .any(|word| word == name)
}

const MAX_WORK: usize = 8192;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    List,
    Set,
    Tuple,
    Range,
}

#[derive(Clone)]
enum Value {
    Int(i64),
    Bool(bool),
    Text(String),
    Seq(Kind, Rc<Vec<Value>>),
}
impl Value {
    fn int(&self) -> Option<i64> {
        if let Self::Int(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    fn number(n: i64, js: bool) -> Option<Self> {
        (!js || n.unsigned_abs() < (1 << 53)).then_some(Self::Int(n))
    }
    fn seq(kind: Kind, xs: Vec<Self>) -> Option<Self> {
        // Flat, homogeneous sequences only. This also bounds copying and
        // prevents cycles or nested aliases when mutating a list.
        if xs.len() > MAX_ITEMS
            || !(xs.iter().all(|x| matches!(x, Self::Int(_)))
                || xs.iter().all(|x| matches!(x, Self::Text(_))))
        {
            return None;
        }
        Some(Self::Seq(kind, Rc::new(xs)))
    }
    fn items(&self) -> Option<Vec<Self>> {
        match self {
            Self::Text(s) => Some(s.chars().map(|c| Self::Text(c.to_string())).collect()),
            Self::Seq(kind, xs) if *kind != Kind::Set => Some(xs.as_ref().clone()),
            _ => None,
        }
    }
    fn truth(&self, js: bool) -> Option<bool> {
        Some(match self {
            Self::Int(n) => *n != 0,
            Self::Bool(b) => *b,
            Self::Text(s) => !s.is_empty(),
            Self::Seq(_, xs) => js || !xs.is_empty(),
        })
    }
}

// Each nested expression, iteration and callback consumes a shared budget,
// including expressions evaluated in a temporary lexical scope.
#[derive(Clone)]
struct Env {
    js: bool,
    vars: Vec<(String, Value, bool)>,
    fuel: Rc<Cell<usize>>,
    iterating: Option<Rc<Vec<Value>>>,
}
fn tokenize(input: &str) -> Option<Vec<&str>> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"'[a-zA-Z0-9 _.,/+-]*'|"[a-zA-Z0-9 _.,/+-]*"|[a-zA-Z_]\w*|[0-9]+|===|!==|==|!=|<=|>=|=>|//=|\+=|-=|\*=|%=|//|\*\*|\+\+|--|\S"#).unwrap()
    });
    let tokens: Vec<_> = TOKEN
        .find_iter(input)
        .take(257)
        .map(|m| m.as_str())
        .collect();
    (tokens.len() <= 256).then_some(tokens)
}
impl Env {
    fn new(js: bool) -> Self {
        Self {
            js,
            vars: vec![],
            fuel: Rc::new(Cell::new(MAX_WORK)),
            iterating: None,
        }
    }
    fn tick(&self) -> Option<()> {
        self.fuel.set(self.fuel.get().checked_sub(1)?);
        Some(())
    }
    fn get(&self, name: &str) -> Option<Value> {
        Some(self.vars.iter().rev().find(|v| v.0 == name)?.1.clone())
    }
    fn bind(&mut self, name: &str, value: Value, constant: bool) -> Option<()> {
        if self.vars.len() >= 32 || !identifier(name, self.js) {
            return None;
        }
        self.vars.push((name.into(), value, constant));
        Some(())
    }
    fn assign(&mut self, name: &str, value: Value) -> Option<()> {
        if let Some(v) = self.vars.iter_mut().rev().find(|v| v.0 == name) {
            if v.2 {
                return None;
            }
            v.1 = value;
            Some(())
        } else if !self.js {
            self.bind(name, value, false)
        } else {
            None
        }
    }
    fn eval(&self, tokens: &[&str], depth: u8) -> Option<Value> {
        let mut p = Parser { tokens, env: self };
        let value = p.expr(0, depth)?;
        p.tokens.is_empty().then_some(value)
    }
    fn replace_list(&mut self, old: &Rc<Vec<Value>>, items: Vec<Value>) -> Option<()> {
        if self
            .iterating
            .as_ref()
            .is_some_and(|xs| Rc::ptr_eq(old, xs))
        {
            return None;
        }
        let updated = Value::seq(Kind::List, items)?;
        for (_, v, _) in &mut self.vars {
            if matches!(v,Value::Seq(Kind::List,xs) if Rc::ptr_eq(xs,old)) {
                *v = updated.clone();
            }
        }
        Some(())
    }
    fn mutate(&mut self, name: &str, method: &str, args: &[&str]) -> Option<Option<Value>> {
        let Value::Seq(Kind::List, old) = self.get(name)? else {
            return None;
        };
        let mut items = old.as_ref().clone();
        let mut parser = Parser {
            tokens: args,
            env: self,
        };
        let mut args = parser.arguments(")", MAX_DEPTH)?;
        if !parser.tokens.is_empty() {
            return None;
        }
        let n = items.len() as i64;
        let result = match (self.js, method, args.len()) {
            (false, "append", 1) => {
                items.push(args.pop()?);
                None
            }
            (false, "extend", 1) => {
                items.extend(args.pop()?.items()?);
                None
            }
            (false, "reverse", 0) => {
                items.reverse();
                None
            }
            (false, "sort", 0) => {
                sort_values(&mut items, false)?;
                None
            }
            (true, "push", _) => {
                items.extend(args);
                Some(Value::Int(items.len() as i64))
            }
            (true, "unshift", _) => {
                items.splice(0..0, args);
                Some(Value::Int(items.len() as i64))
            }
            (true, "shift", 0) if n > 0 => Some(items.remove(0)),
            (_, "pop", 0) => Some(items.pop()?),
            (false, "pop", 1) => Some(items.remove(index(args[0].int()?, n, false)?)),
            (true, "splice", 1..) => {
                let start = bound(args[0].int()?, n) as usize;
                let count = if args.len() > 1 {
                    args[1].int()?.clamp(0, n)
                } else {
                    n
                };
                let end = (start + count as usize).min(items.len());
                let removed = items.splice(start..end, args.into_iter().skip(2)).collect();
                Some(Value::seq(Kind::List, removed)?)
            }
            _ => return None,
        };
        self.replace_list(&old, items)?;
        Some(result)
    }
    // Only plain Python names can be targets, with at most one starred
    // capture. Evaluate the entire source before writing any target.
    fn unpack(&mut self, lhs: &[&str], rhs: &[&str]) -> Option<()> {
        let targets = lhs.split(|t| *t == ",").collect::<Vec<_>>();
        let rest = targets.iter().position(|t| t.first() == Some(&"*"));
        let values = self.eval(rhs, MAX_DEPTH)?.items()?;
        let count = values
            .len()
            .checked_sub(targets.len() - usize::from(rest.is_some()))?;
        if rest.is_none() && count != 0 {
            return None;
        }
        let mut source = values.into_iter();
        for (i, target) in targets.into_iter().enumerate() {
            let (name, value) = match target {
                [name] => (*name, source.next()?),
                ["*", name] if rest == Some(i) => (
                    *name,
                    Value::seq(Kind::List, source.by_ref().take(count).collect())?,
                ),
                _ => return None,
            };
            self.assign(name, value)?;
        }
        Some(())
    }
    fn statement(&mut self, tokens: &[&str]) -> Option<()> {
        self.tick()?;
        if let [name, ".", method, "(", args @ ..] = tokens {
            self.mutate(name, method, args)?;
            return Some(());
        }
        if !self.js && matches!(tokens, [_, ",", ..] | ["*", _, ",", ..]) {
            let (lhs, rhs) = split_top(tokens, &["="])?;
            return self.unpack(lhs, rhs);
        }
        let (decl, tokens) = match tokens {
            [d @ ("const" | "let" | "var"), rest @ ..] if self.js => (Some(*d), rest),
            _ => (None, tokens),
        };
        let (name, idx, op, rhs) = match tokens {
            [name, op, rhs @ ..] if *op != "[" => (*name, None, *op, rhs),
            [name, "[", tail @ ..] if decl.is_none() => {
                let (idx, rest) = split_top(tail, &["]"])?;
                let [op, rhs @ ..] = rest else {
                    return None;
                };
                (*name, Some(self.eval(idx, MAX_DEPTH)?.int()?), *op, rhs)
            }
            _ => return None,
        };
        if !identifier(name, self.js)
            || !matches!(op, "=" | "+=" | "-=" | "*=" | "%=" | "//=")
            || (self.js && op == "//=")
        {
            return None;
        }
        let value = match rhs {
            [target, ".", method @ ("splice" | "push" | "pop" | "shift" | "unshift"), "(", args @ ..]
                if idx.is_none() && op == "=" =>
            {
                self.mutate(target, method, args)??
            }
            _ => self.eval(rhs, MAX_DEPTH)?,
        };
        if let Some(d) = decl {
            if op != "=" || self.get(name).is_some() {
                return None;
            }
            return self.bind(name, value, d == "const");
        }
        let update = |old: Value| {
            if op == "=" {
                Some(value.clone())
            } else {
                apply(old, op.strip_suffix('=')?, value.clone(), self.js)
            }
        };
        if let Some(idx) = idx {
            let Value::Seq(Kind::List, xs) = self.get(name)? else {
                return None;
            };
            let mut items = xs.as_ref().clone();
            let i = index(idx, items.len() as i64, self.js)?;
            items[i] = update(items[i].clone())?;
            return self.replace_list(&xs, items);
        }
        if op == "=" {
            return self.assign(name, value);
        }
        let old = self.get(name)?;
        let changed = update(old.clone())?;
        if let Value::Seq(Kind::List, old) = old {
            return self.replace_list(&old, changed.items()?);
        }
        self.assign(name, changed)
    }
}

fn program(code: &str, js: bool, goal: Goal<'_>) -> Option<Value> {
    let mut env = Env::new(js);
    let mut lines: Vec<_> = code.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() > 64 {
        return None;
    }
    let last = if matches!(goal, Goal::Variable(_)) {
        None
    } else {
        Some(lines.pop()?)
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if !js && line.starts_with("for ") {
            let start = i;
            while lines.get(i).is_some_and(|l| l.starts_with(' ')) {
                i += 1;
            }
            python_loop(&mut env, line, &lines[start..i])?;
        } else {
            if !js && line.starts_with(char::is_whitespace) {
                return None;
            }
            for stmt in line.trim_end().trim_end_matches(';').split(';') {
                env.statement(&tokenize(stmt)?)?;
            }
        }
    }
    if let Goal::Variable(name) = goal {
        return env.get(name);
    }
    let line = last?;
    if !js && line.starts_with(char::is_whitespace) {
        return None;
    }
    let mut parts = line.trim_end_matches(';').split(';');
    let last = parts.next_back()?;
    for stmt in parts {
        env.statement(&tokenize(stmt)?)?;
    }
    let tokens = tokenize(last)?;
    let args = match (js, tokens.as_slice()) {
        (_, expr) if matches!(goal, Goal::Expression) => expr,
        (true, ["console", ".", "log", "(", args @ .., ")"])
        | (false, ["print", "(", args @ .., ")"]) => args,
        _ => return None,
    };
    env.eval(args, MAX_DEPTH)
}

// Simple Python for suites with optional conditional continue. Reject any
// write to the iterated list (even via aliases) to avoid snapshot semantics.
fn python_loop(env: &mut Env, header: &str, body: &[&str]) -> Option<()> {
    let tokens = tokenize(header)?;
    let ["for", name, "in", source @ .., ":"] = tokens.as_slice() else {
        return None;
    };
    let iterable = env.eval(source, MAX_DEPTH)?;
    if let Value::Seq(Kind::List, xs) = &iterable {
        env.iterating = Some(xs.clone());
    }
    let items = iterable.items()?;
    if items.is_empty() {
        return None;
    }
    let indent = body.first()?.len() - body.first()?.trim_start().len();
    let mut suite = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let line = body[i].strip_prefix(&" ".repeat(indent))?;
        if line.starts_with(char::is_whitespace) {
            return None;
        }
        i += 1;
        let tokens = tokenize(line)?;
        if matches!(tokens.as_slice(), ["if", .., ":"]) {
            let next = body.get(i)?;
            if next.trim() != "continue" || !next.starts_with(&" ".repeat(indent + 1)) {
                return None;
            }
            i += 1;
            let mut cond = tokens;
            cond.push("continue");
            suite.push(cond);
        } else {
            suite.push(tokens);
        }
    }
    let mut visited = 0;
    for item in items {
        env.assign(name, item)?;
        for (i, tokens) in suite.iter().enumerate() {
            visited = visited.max(i + 1);
            if let ["if", cond @ .., ":", "continue"] = tokens.as_slice() {
                if env.eval(cond, MAX_DEPTH)?.truth(false)? {
                    break;
                }
            } else {
                env.statement(tokens)?;
            }
        }
    }
    env.iterating = None;
    (visited == suite.len()).then_some(())
}
// Split at a delimiter in the current scope only.
type Tokens<'a> = &'a [&'a str];
fn split_top<'a>(tokens: Tokens<'a>, seps: &[&str]) -> Option<(Tokens<'a>, Tokens<'a>)> {
    let mut stack = Vec::new();
    for (i, &tok) in tokens.iter().enumerate() {
        if stack.is_empty() && seps.contains(&tok) {
            return Some((&tokens[..i], &tokens[i + 1..]));
        }
        match tok {
            "[" => stack.push("]"),
            "(" => stack.push(")"),
            "{" => stack.push("}"),
            "]" | ")" | "}" => {
                if stack.pop() != Some(tok) {
                    return None;
                }
            }
            _ => (),
        }
    }
    None
}
struct Parser<'a> {
    tokens: Tokens<'a>,
    env: &'a Env,
}
impl<'a> Parser<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let (t, rest) = self.tokens.split_first()?;
        self.tokens = rest;
        Some(t)
    }
    fn eat(&mut self, t: &str) -> bool {
        if self.tokens.first() == Some(&t) {
            self.tokens = &self.tokens[1..];
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &str) -> Option<()> {
        self.eat(t).then_some(())
    }
    fn arguments(&mut self, close: &str, depth: u8) -> Option<Vec<Value>> {
        let mut args = Vec::new();
        while !self.eat(close) {
            args.push(self.expr(0, depth)?);
            if !self.eat(",") {
                self.expect(close)?;
                break;
            }
        }
        Some(args)
    }
    fn comprehension(&mut self, close: &str, depth: u8) -> Option<Option<Value>> {
        let (inner, rest) = split_top(self.tokens, &[close])?;
        let Some((item, clauses)) = split_top(inner, &["for"]) else {
            return Some(None);
        };
        self.tokens = rest;
        let mut result = Vec::new();
        collect(self.env, item, clauses, &mut result, depth)?;
        // With zero visits we cannot validate the result expression.
        if result.is_empty() {
            return None;
        }
        Some(Some(Value::seq(Kind::List, result)?))
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<Value> {
        let depth = depth.checked_sub(1)?;
        self.env.tick()?;
        let js = self.env.js;
        let mut value = match self.next()? {
            "(" => {
                let first = self.expr(0, depth)?;
                if !js && self.eat(",") {
                    let mut others = self.arguments(")", depth)?;
                    others.insert(0, first);
                    Value::seq(Kind::Tuple, others)?
                } else {
                    self.expect(")")?;
                    first
                }
            }
            sign @ ("+" | "-") => {
                let n = self.expr(4, depth)?.int()?;
                if js && sign == "-" && n == 0 {
                    return None;
                }
                Value::Int(if sign == "-" { n.checked_neg()? } else { n })
            }
            "[" => {
                if let Some(items) = if js {
                    None
                } else {
                    self.comprehension("]", depth)?
                } {
                    items
                } else {
                    Value::seq(Kind::List, self.arguments("]", depth)?)?
                }
            }
            "{" if !js => {
                let items = self.arguments("}", depth)?;
                if items.is_empty() {
                    return None;
                }
                unique(items)?
            }
            s if (2..=MAX_ITEMS + 2).contains(&s.len()) && s.starts_with(['\'', '"']) => {
                Value::Text(s[1..s.len() - 1].to_owned())
            }
            s if s.starts_with(|c: char| c.is_ascii_digit()) => {
                if s.len() > 1 && s.starts_with('0') {
                    return None;
                }
                Value::number(s.parse().ok()?, js)?
            }
            name if !js && self.eat("(") => {
                if name == "sorted" {
                    let value = self.expr(0, depth)?;
                    let by_len = self.eat(",");
                    if by_len {
                        self.expect("key")?;
                        self.expect("=")?;
                        self.expect("len")?;
                    }
                    self.expect(")")?;
                    let mut xs = match value {
                        Value::Seq(_, xs) => xs.as_ref().clone(),
                        s @ Value::Text(_) => s.items()?,
                        _ => return None,
                    };
                    sort_values(&mut xs, by_len)?;
                    Value::seq(Kind::List, xs)?
                } else {
                    let args = if matches!(name, "min" | "max" | "list" | "set" | "sum") {
                        if let Some(v) = self.comprehension(")", depth)? {
                            vec![v]
                        } else {
                            self.arguments(")", depth)?
                        }
                    } else {
                        self.arguments(")", depth)?
                    };
                    builtin(name, args)?
                }
            }
            "True" if !js => Value::Bool(true),
            "False" if !js => Value::Bool(false),
            "true" if js => Value::Bool(true),
            "false" if js => Value::Bool(false),
            name => self.env.get(name)?,
        };
        loop {
            if self.eat("[") {
                value = self.slice(value, depth)?;
            } else if self.eat(".") {
                value = self.method(value, depth)?;
            } else {
                break;
            }
        }
        while let Some(&op) = self.tokens.first() {
            let p = match op {
                "===" | "!==" if js => 1,
                "==" | "!=" | "<" | ">" | "<=" | ">=" => 1,
                "+" | "-" => 2,
                "*" | "%" => 3,
                "/" if js => 3,
                "//" if !js => 3,
                "**" if !js => 4,
                _ => break,
            };
            if p < min {
                break;
            }
            self.next()?;
            let rhs = self.expr(if p == 4 { p } else { p + 1 }, depth)?;
            value = apply(value, op, rhs, js)?;
        }
        if min == 0 && js && self.eat("?") {
            let yes = self.expr(0, depth)?;
            self.expect(":")?;
            let no = self.expr(0, depth)?;
            value = if value.truth(true)? { yes } else { no };
        } else if min == 0 && !js && self.eat("if") {
            let condition = self.expr(1, depth)?;
            self.expect("else")?;
            let no = self.expr(0, depth)?;
            if !condition.truth(false)? {
                value = no;
            }
        }
        Some(value)
    }

    fn slice(&mut self, value: Value, depth: u8) -> Option<Value> {
        let xs = value.items()?;
        let n = xs.len() as i64;
        let first = if self.tokens.first() == Some(&":") {
            None
        } else {
            Some(self.expr(0, depth)?.int()?)
        };
        if self.eat("]") {
            return Some(xs[index(first?, n, self.env.js)?].clone());
        }
        if self.env.js {
            return None;
        }
        self.expect(":")?;
        let last = if matches!(self.tokens.first(), Some(&":" | &"]")) {
            None
        } else {
            Some(self.expr(0, depth)?.int()?)
        };
        let step = if self.eat(":") && self.tokens.first() != Some(&"]") {
            self.expr(0, depth)?.int()?
        } else {
            1
        };
        self.expect("]")?;
        let (a, b) = if step < 0 { (n - 1, -1) } else { (0, n) };
        let adjust = |i| offset(i, n).clamp(a.min(b), a.max(b));
        let result = sequence(first.map_or(a, adjust), last.map_or(b, adjust), step)?
            .into_iter()
            .map(|i| xs[i as usize].clone())
            .collect();
        match value {
            Value::Text(_) => join(result, "", false),
            Value::Seq(kind, _) => Value::seq(kind, result),
            _ => None,
        }
    }

    fn method(&mut self, value: Value, depth: u8) -> Option<Value> {
        let name = self.next()?;
        let js = self.env.js;
        if js && name == "length" {
            return Some(Value::Int(value.items()?.len() as i64));
        }
        self.expect("(")?;
        if js && matches!(name, "map" | "filter" | "reduce") {
            let Value::Seq(Kind::List, xs) = value else {
                return None;
            };
            return self.callback(name, &xs, depth);
        }
        let args = if !js && name == "join" {
            if let Some(v) = self.comprehension(")", depth)? {
                vec![v]
            } else {
                self.arguments(")", depth)?
            }
        } else {
            self.arguments(")", depth)?
        };
        match (js, value, name, args.as_slice()) {
            (false, Value::Text(s), "join", [xs]) => join(xs.items()?, &s, false),
            (false, Value::Text(s), "count", [Value::Text(sub)]) => {
                Some(Value::Int(s.matches(sub).count() as i64))
            }
            (false, Value::Text(s), "strip", []) | (true, Value::Text(s), "trim", []) => {
                Some(Value::Text(s.trim().to_owned()))
            }
            (false, Value::Text(s), "find", [Value::Text(sub)])
            | (true, Value::Text(s), "indexOf", [Value::Text(sub)]) => {
                Some(Value::Int(s.find(sub).map_or(-1, |i| i as i64)))
            }
            (false, Value::Text(s), "replace", [Value::Text(from), Value::Text(to)]) => {
                let replaced = s.replace(from, to);
                (replaced.len() <= MAX_ITEMS).then_some(Value::Text(replaced))
            }
            (false, Value::Text(s), "split", []) => Value::seq(
                Kind::List,
                s.split_ascii_whitespace()
                    .map(|v| Value::Text(v.into()))
                    .collect(),
            ),
            (true, v @ Value::Text(_), "split", [Value::Text(sep)]) if sep.is_empty() => {
                Value::seq(Kind::List, v.items()?)
            }
            (_, Value::Text(s), "split", [Value::Text(sep)]) if !sep.is_empty() => Value::seq(
                Kind::List,
                s.split(sep).map(|v| Value::Text(v.into())).collect(),
            ),
            (false, Value::Text(s), "upper", []) | (true, Value::Text(s), "toUpperCase", []) => {
                Some(Value::Text(s.to_ascii_uppercase()))
            }
            (false, Value::Text(s), "lower", []) | (true, Value::Text(s), "toLowerCase", []) => {
                Some(Value::Text(s.to_ascii_lowercase()))
            }
            (false, Value::Seq(Kind::List | Kind::Tuple, xs), "count", [Value::Int(n)]) => Some(
                Value::Int(xs.iter().filter(|x| x.int() == Some(*n)).count() as i64),
            ),
            (true, Value::Seq(Kind::List, xs), "join", [Value::Text(sep)]) => {
                join(xs.as_ref().clone(), sep, true)
            }
            (true, Value::Seq(Kind::List, xs), "join", []) => join(xs.as_ref().clone(), ",", true),
            (true, v, "slice", args) if args.len() <= 2 => {
                let xs = v.items()?;
                let n = xs.len() as i64;
                let start = if args.is_empty() {
                    0
                } else {
                    bound(args[0].int()?, n)
                };
                let end = if args.len() < 2 {
                    n
                } else {
                    bound(args[1].int()?, n)
                };
                let result = xs[start as usize..end.max(start) as usize].to_vec();
                if matches!(v, Value::Text(_)) {
                    join(result, "", false)
                } else {
                    Value::seq(Kind::List, result)
                }
            }
            _ => None,
        }
    }
    fn callback(&mut self, name: &str, xs: &[Value], depth: u8) -> Option<Value> {
        let (args, rest) = split_top(self.tokens, &[")"])?;
        self.tokens = rest;
        let (params, tail) = split_top(args, &["=>"])?;
        let params = match params {
            [a] | ["(", a, ")"] => vec![*a],
            ["(", a, ",", b, ")"] if a != b => vec![*a, *b],
            ["(", a, ",", b, ",", c, ")"] if a != b && a != c && b != c => vec![*a, *b, *c],
            _ => return None,
        };
        let reduce = name == "reduce";
        if params.len() > 2 + usize::from(reduce) {
            return None;
        }
        let (expr, mut acc, start) = if let Some((expr, init)) = split_top(tail, &[","]) {
            if !reduce {
                return None;
            }
            (expr, Some(self.env.eval(init, depth)?), 0)
        } else if reduce {
            (tail, Some(xs.first()?.clone()), 1)
        } else {
            (tail, None, 0)
        };
        if start >= xs.len() {
            return None;
        }
        let mut result = Vec::new();
        for (i, item) in xs.iter().enumerate().skip(start) {
            let mut local = self.env.clone();
            let args = acc
                .take()
                .into_iter()
                .chain([item.clone(), Value::Int(i as i64)]);
            for (param, v) in params.iter().zip(args) {
                local.bind(param, v, false)?;
            }
            let v = local.eval(expr, depth)?;
            match name {
                "map" => result.push(v),
                "filter" if v.truth(true)? => result.push(item.clone()),
                "filter" => (),
                "reduce" => acc = Some(v),
                _ => return None,
            }
        }
        if reduce {
            acc
        } else {
            Value::seq(Kind::List, result)
        }
    }
}

fn collect(
    env: &Env,
    item: Tokens,
    clauses: Tokens,
    result: &mut Vec<Value>,
    depth: u8,
) -> Option<()> {
    let depth = depth.checked_sub(1)?;
    let [name, "in", source @ ..] = clauses else {
        return None;
    };
    let (source, remaining) = split_top(source, &["for", "if"])
        .map_or((source, &source[source.len()..]), |(s, _)| {
            (s, &source[s.len()..])
        });
    let items = env.eval(source, depth)?.items()?;
    for x in items {
        env.tick()?;
        let mut local = env.clone();
        local.bind(name, x, false)?;
        if let ["for", tail @ ..] = remaining {
            collect(&local, item, tail, result, depth)?;
            continue;
        }
        if let ["if", cond @ ..] = remaining {
            if !local.eval(cond, depth)?.truth(false)? {
                continue;
            }
        }
        if result.len() >= MAX_ITEMS {
            return None;
        }
        result.push(local.eval(item, depth)?);
    }
    Some(())
}

fn offset(i: i64, n: i64) -> i64 {
    if i < 0 {
        i + n
    } else {
        i
    }
}
fn bound(i: i64, n: i64) -> i64 {
    offset(i, n).clamp(0, n)
}
fn index(i: i64, n: i64, js: bool) -> Option<usize> {
    let i = if js { i } else { offset(i, n) };
    (0..n).contains(&i).then_some(i as usize)
}
fn join(xs: Vec<Value>, sep: &str, js: bool) -> Option<Value> {
    let mut s = String::new();
    for (i, v) in xs.into_iter().enumerate() {
        if i > 0 {
            s.push_str(sep);
        }
        match v {
            Value::Text(t) => s.push_str(&t),
            Value::Int(n) if js => s.push_str(&n.to_string()),
            _ => return None,
        }
        if s.len() > MAX_ITEMS {
            return None;
        }
    }
    Some(Value::Text(s))
}
fn apply(a: Value, op: &str, b: Value, js: bool) -> Option<Value> {
    match (a, op, b) {
        (Value::Text(a), "+", Value::Text(b)) if a.len() + b.len() <= MAX_ITEMS => {
            Some(Value::Text(a + &b))
        }
        (Value::Seq(Kind::List, a), "+", Value::Seq(Kind::List, b)) if !js => {
            Value::seq(Kind::List, a.iter().chain(b.iter()).cloned().collect())
        }
        (Value::Text(a), "==" | "===", Value::Text(b)) => Some(Value::Bool(a == b)),
        (Value::Text(a), "!=" | "!==", Value::Text(b)) => Some(Value::Bool(a != b)),
        (v, "*", Value::Int(n)) | (Value::Int(n), "*", v)
            if !js && matches!(v, Value::Seq(Kind::List, _) | Value::Text(_)) =>
        {
            let n = usize::try_from(n.max(0)).ok()?;
            let items = v.items()?;
            if n > MAX_ITEMS || n.checked_mul(items.len())? > MAX_ITEMS {
                return None;
            }
            let xs = (0..n).flat_map(|_| items.iter().cloned()).collect();
            if matches!(v, Value::Text(_)) {
                join(xs, "", false)
            } else {
                Value::seq(Kind::List, xs)
            }
        }
        (a, op, b) => binary(a.int()?, op, b.int()?, js),
    }
}
fn sort_values(items: &mut [Value], by_len: bool) -> Option<()> {
    if items.iter().all(|v| matches!(v, Value::Text(_))) {
        items.sort_by(|a, b| match (a, b) {
            (Value::Text(a), Value::Text(b)) if by_len => a.len().cmp(&b.len()),
            (Value::Text(a), Value::Text(b)) => a.cmp(b),
            _ => unreachable!(),
        });
    } else if !by_len {
        items.sort_by_key(Value::int);
    } else {
        return None;
    }
    Some(())
}
fn unique(xs: Vec<Value>) -> Option<Value> {
    let mut xs = xs.iter().map(Value::int).collect::<Option<Vec<_>>>()?;
    xs.sort_unstable();
    xs.dedup();
    Value::seq(Kind::Set, xs.into_iter().map(Value::Int).collect())
}
fn builtin(name: &str, mut args: Vec<Value>) -> Option<Value> {
    if name == "range" {
        let (start, end, step) = match args.as_slice() {
            [Value::Int(n)] => (0, *n, 1),
            [Value::Int(a), Value::Int(b)] => (*a, *b, 1),
            [Value::Int(a), Value::Int(b), Value::Int(c)] => (*a, *b, *c),
            _ => return None,
        };
        return Value::seq(
            Kind::Range,
            sequence(start, end, step)?
                .into_iter()
                .map(Value::Int)
                .collect(),
        );
    }
    if args.len() > 1 && matches!(name, "min" | "max") {
        args = vec![Value::seq(Kind::List, args)?];
    }
    if args.len() != 1 {
        return None;
    }
    let arg = args.pop()?;
    match (name, arg) {
        ("abs", Value::Int(n)) => Some(Value::Int(n.checked_abs()?)),
        ("str", Value::Int(n)) => Some(Value::Text(n.to_string())),
        ("int", Value::Text(s)) => Some(Value::Int(s.trim().parse().ok()?)),
        ("len", Value::Text(s)) => Some(Value::Int(s.len() as i64)),
        ("len", Value::Seq(_, xs)) => Some(Value::Int(xs.len() as i64)),
        ("list", v) => Value::seq(Kind::List, v.items()?),
        ("set", Value::Seq(_, xs)) => unique(xs.as_ref().clone()),
        ("sum" | "min" | "max", Value::Seq(_, xs)) => {
            let ns = xs.iter().map(Value::int).collect::<Option<Vec<_>>>()?;
            Some(Value::Int(match name {
                "min" => ns.into_iter().min()?,
                "max" => ns.into_iter().max()?,
                _ => ns.into_iter().try_fold(0_i64, i64::checked_add)?,
            }))
        }
        _ => None,
    }
}

fn binary(a: i64, op: &str, b: i64, js: bool) -> Option<Value> {
    let n = match op {
        "+" => a.checked_add(b)?,
        "-" => a.checked_sub(b)?,
        "*" => a.checked_mul(b)?,
        "**" if (0..=63).contains(&b) => a.checked_pow(b as u32)?,
        "/" if a.checked_rem(b)? == 0 => a.checked_div(b)?,
        "//" | "%" => {
            let r = a.checked_rem(b)?;
            let adjust = !js && r != 0 && (r < 0) != (b < 0);
            if op == "//" {
                a.checked_div(b)?.checked_sub(i64::from(adjust))?
            } else if adjust {
                r.checked_add(b)?
            } else {
                r
            }
        }
        "==" | "===" => return Some(Value::Bool(a == b)),
        "!=" | "!==" => return Some(Value::Bool(a != b)),
        "<" => return Some(Value::Bool(a < b)),
        ">" => return Some(Value::Bool(a > b)),
        "<=" => return Some(Value::Bool(a <= b)),
        ">=" => return Some(Value::Bool(a >= b)),
        _ => return None,
    };
    // JavaScript preserves the sign of zero in these operations. An integer
    // trace cannot reproduce its display (e.g. console.log(-4 % 2)).
    if js
        && n == 0
        && match op {
            "*" | "/" => (a < 0) != (b < 0),
            "%" => a < 0,
            _ => false,
        }
    {
        return None;
    }
    Value::number(n, js)
}

fn sequence(mut i: i64, end: i64, step: i64) -> Option<Vec<i64>> {
    if step == 0 {
        return None;
    }
    let mut xs = Vec::new();
    while if step > 0 { i < end } else { i > end } {
        if xs.len() >= MAX_ITEMS {
            return None;
        }
        xs.push(i);
        i = i.checked_add(step)?;
    }
    Some(xs)
}

// Run only an explicitly requested result, independently of the model.
// No reformatting arbitrary snippets into expressions or extracting partial
// statements from a larger assignment.
fn run_guest(
    code: &str,
    goal: Goal<'_>,
    format: &str,
    question: &str,
    requested: Option<&str>,
) -> Option<String> {
    use super::vm::{evaluate, Output};
    let literal = format.contains("literal") || format.contains("repr");
    if question
        .split_whitespace()
        .any(|w| matches!(w, "last" | "final"))
        && matches!(goal, Goal::Printed)
    {
        return None;
    }
    if format.contains("json") || code.contains('`') {
        return None;
    }
    let mode = if literal {
        Output::Literal
    } else {
        Output::Value
    };
    let value = match goal {
        Goal::Printed if !literal && code.contains("print(") => evaluate(code, Output::Printed)?,
        Goal::Variable(name) if identifier(name, false) => {
            evaluate(&format!("{code}\n{name}"), mode)?
        }
        Goal::Call(name, args)
            if identifier(name, false)
                && code
                    .lines()
                    .any(|line| line.starts_with(&format!("def {name}("))) =>
        {
            evaluate(&format!("{code}\n{name}({args})"), mode)?
        }
        Goal::Expression if !code.contains(['\n', ';']) => evaluate(code, mode)?,
        _ => return None,
    };
    if value.trim() != value
        || value.is_empty()
        || (matches!(requested, Some("integer" | "digits" | "count"))
            || format.contains("as an integer")
            || question.contains(" integer "))
            && value.parse::<i128>().is_err()
        || (requested == Some("number")
            || format.contains("numeric")
            || format.contains("as a number")
            || question.contains(" number "))
            && !value.parse::<f64>().ok()?.is_finite()
        || matches!(requested, Some("word" | "letters"))
            && !value.chars().all(|c| c.is_alphabetic())
        || requested == Some("boolean") && !matches!(value.as_str(), "True" | "False")
        || matches!(requested, Some("list" | "array"))
            && !(value.starts_with('[') && value.ends_with(']'))
    {
        return None;
    }
    Some(value)
}

// Output-only questions often begin with a description of the program. Accept
// a single declarative context sentence and an explicit, whole-program target.
// Never extract and execute just a convenient subset of the provided body.
fn described_python(task: &str) -> Option<String> {
    use super::vm::{evaluate, Output};
    let (intro, body) = task.split_once('\n')?;
    if intro.len() > 400 || !intro.is_ascii() || task.len() > 4096 {
        return None;
    }
    let lower = intro.to_ascii_lowercase();
    if !lower.contains("python")
        || [
            "javascript",
            "before ",
            "instead",
            "unless ",
            "after changing",
            "should ",
            "if ",
            "except ",
            "last line",
            "first line",
            "explain",
            "ignore ",
            "without ",
            "debug ",
            "correct ",
            "modify ",
            "replace ",
            "assuming ",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return None;
    }
    let body = body.trim();
    let code = if let Some(block) = body.strip_prefix("```") {
        let (label, text) = block.split_once('\n')?;
        if !matches!(label.trim(), "py" | "python" | "python3" | "") {
            return None;
        }
        text.strip_suffix("```")?.trim()
    } else {
        body
    };
    if code.contains('`') || code.contains("___") || code.contains("_sb_json") || code.is_empty() {
        return None;
    }
    static ARRAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix-u)^(?:(?:I|we|our|my|this|the)\s+[a-z0-9'\x20-]{1,110}\.\s+)?
        (?:in\s+python(?:\s*3)?,?\s+)?what\s+
        (?:is\s+(?:the\s+)?(?:final\s+)?value\s+of|value\s+(?:ends\s+up|is\s+left)\s+in)
        \s+`?([a-z_]\w*)`?(?:\s+(?:in|under)\s+python(?:\s*3)?|
        \s+after\s+(?:this|the)\s+python(?:\s*3)?(?:\s+[a-z]+){1,4})?
        \?\s+(?:(?:just\s+)?(?:reply|return|give|provide|answer|respond)(?:\s+with)?\s+)?
        (?:only\s+(?:with\s+)?|just\s+)?(?:(?:a|an|the)\s+)?json\s+(array|object)
        (?:\s+of\s+(numbers|integers|pairs|strings))?(?:\s+(?:only|alone))?[.!]?$",
        )
        .unwrap()
    });
    let intro = intro.trim();
    if let Some(c) = ARRAY.captures(intro) {
        if ![" only", " just", " alone", "just "]
            .iter()
            .any(|s| lower.contains(s))
        {
            return None;
        }
        let name = c.get(1)?.as_str();
        if !identifier(name, false) || c[2].eq_ignore_ascii_case("object") && c.get(3).is_some() {
            return None;
        }
        let source = format!("{code}\nimport json as _sb_json\n_sb_json.dumps({name})");
        let answer = evaluate(&source, Output::Value)?;
        let value: serde_json::Value = serde_json::from_str(&answer).ok()?;
        if c[2].eq_ignore_ascii_case("object") {
            value.as_object()?;
        } else {
            let items = value.as_array()?;
            if let Some(shape) = c.get(3) {
                let shape = shape.as_str().to_ascii_lowercase();
                if !items.iter().all(|v| match shape.as_str() {
                    "integers" => v.is_i64() || v.is_u64(),
                    "numbers" => v.is_number(),
                    "strings" => v.is_string(),
                    "pairs" => v.as_array().is_some_and(|pair| pair.len() == 2),
                    _ => false,
                }) {
                    return None;
                }
            }
        }
        return Some(value.to_string());
    }
    static PRINT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix-u)^(?:(?:I|we|our|my|this|the)\s+[a-z0-9'\x20-]{1,110}\.\s+)?
         (?:(?:in\s+python(?:\s*3)?,?\s+)?what\s+(?:(?:exact\s+)?(?:line|integers|output)\s+)?
          (?:does|will)\s+(?:this|the)(?:\s+[a-z0-9_-]+){0,7}\s+print\?
          |(?:trace\s+this|one|two|three|several|some|the|this)\s+[a-z0-9'\x20-]{1,90}\.)
         \s+(?:return|give|reply|answer)(?:\s+with)?\s+(?:(only|just)\s+)?(?:the\s+|that\s+)?
         (?:printed\s+)?(characters|(?:two\s+)?integers|line|(?:comma-separated\s+)?output)
         (?:,?\s+(?:in\s+order|separated\s+by\s+a\s+space))?(?:\s+(only|alone))?[.!]?$",
        )
        .unwrap()
    });
    let caps = PRINT.captures(intro)?;
    if (caps.get(1).is_none() && caps.get(3).is_none()) || !code.contains("print(") {
        return None;
    }
    let answer = evaluate(code, Output::Printed)?;
    if answer.trim() != answer || answer.is_empty() || answer.contains('\n') {
        return None;
    }
    let shape = caps[2].to_ascii_lowercase();
    if shape.ends_with("integers") {
        let fields = answer.split(' ').collect::<Vec<_>>();
        if shape.starts_with("two ") && fields.len() != 2
            || fields.iter().any(|s| s.parse::<i128>().is_err())
        {
            return None;
        }
    }
    Some(answer)
}

#[cfg(test)]
mod tests {
    use super::solve;

    fn python(code: &str) -> Option<String> {
        solve(&format!(
            "What does this Python code print? Reply with the output only.\n{code}"
        ))
    }

    #[test]
    fn inline_and_text() {
        for (prompt, expected) in [
            ("What does `print('planet'[::-1])` output? Output only.", "tenalp"),
            ("What is the output of console.log(3 * 9)? Reply only with the number.", "27"),
            ("Output only: Python: print(len('blue sky'))", "8"),
            ("Python: print('banana'.count('ana'))\nOutput only.", "1"),
            ("JS: console.log('hello'.length); Reply with just the number.", "5"),
            ("Output only. What does this Python code print?\ns = 'spoon'\nprint(s[1:4] + s[-1])", "poon"),
            ("What does this print? `print(1 + 2)` Answer only.", "3"),
        ] {
            assert_eq!(solve(prompt).as_deref(), Some(expected), "{prompt}");
        }
        for prompt in [
            "Output only: JS: print('hello')",
            "Python: print('user: prompt') Answer only.",
            "Python: print('a\\nb') Answer only.",
            "Output only. print('ta' + 'sk')",
            "Output only. print('dnoyeb'[::-1])",
            "Output only. print('')",
            "What does `print(3)` mean? Output only.",
            "What does print('x') output? Explain, then output only.",
            "Python: print('abc') Reply with just the number.",
            "Output only. print(sum('abc'))",
            "Python: print('abc')",
        ] {
            assert_eq!(solve(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn question_placement_and_exact_targets() {
        for (prompt, expected) in [
            (
                "Python trace: Which letters does the last line print? Give the letters alone.
s=' autumn '; print(s.strip()[::2])",
                "atm",
            ),
            (
                "JS snippet:
```js
const Values = [4,7]; Values.push(2);
```
What is the final value of `Values`? Just the JSON array.",
                "[4, 7, 2]",
            ),
            (
                "In Python, what does `''.join(sorted('cba'))` evaluate to? Only the string.",
                "abc",
            ),
            (
                "What does `maxOf([8, 3, 2])` return? Integer only.
def maxOf(items): return max(items)",
                "8",
            ),
            (
                "Python: a=3; A=9; b=1
Report only the final value of A as an integer.",
                "9",
            ),
            (
                "What string appears in the JavaScript console? Omit quotes and explanation.
console.log('MiXeD'.split('').map(c=>c.toLowerCase()).join('.'));",
                "m.i.x.e.d",
            ),
            (
                "Which number is printed by this Python script? Number only.
a, *xs, z = range(7)
print(sum(xs) + z)",
                "21",
            ),
            (
                "Python: what is the value of `head` at the end of the code? Just the text.
head, tail = '  foo bar  '.split()",
                "foo",
            ),
            (
                "What is the value of middle in JavaScript? Return only the integer.
const middle='hello'.indexOf('ll');",
                "2",
            ),
        ] {
            assert_eq!(solve(prompt).as_deref(), Some(expected), "{prompt}");
        }
        for prompt in [
            "After this JavaScript loop, what is the value of x? Number only.\nlet x=7; x+=1;",
            "What is the final value of x? Reply with only the value of y.
x=1; y=2",
            "What is the value of x after the first line? Answer only.
x=1
x=3",
            "After this loop, what is the value of x? Number only.
x=1; x+=1",
            "What does f(2, x) return? Integer only.
def f(x,y): return x+y",
            "Python: what is the value of t in JavaScript? Integer only.
t=3",
            "What is logged? Answer only.
```python
print(9)
```",
            "What is `3+7`? Give only the word.",
            "Python: a, *b, *c = [1,2,3]; print(a) Output only.",
            "Python: a, b = [1,2,3]; print(a) Output only.",
            "What is printed? Output only.
print(('x'*200).replace('x','yy')[0])",
        ] {
            assert_eq!(solve(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn collections() {
        for (code, expected) in [
            ("items = [1,2,3,4,5,6]\nprint(sum(items[1::2]))", "12"),
            ("print(len(set([4,4,7,5,5,3])))", "4"),
            ("xs = list(range(8))\nprint(xs[20:-8:-3])", "[7, 4, 1]"),
            ("print(sorted({9,4,9,8})[::-1])", "[9, 8, 4]"),
            ("print(max(range(8, -10, -2)[1:]))", "6"),
            ("print(sum([-3,2,1]) == 0)", "True"),
            ("print(-7 // 2 + 7 % -3)", "-6"),
            ("print(-2 ** 2 + 2 ** 3 ** 2)", "508"),
        ] {
            assert_eq!(python(code).as_deref(), Some(expected), "{code}");
        }
    }

    #[test]
    fn calls() {
        let js = "What does this JavaScript function return for roundUp(7)? Respond with only the number.\nfunction roundUp(n) {return n % 2 === 0 ? n : n+1;}";
        assert_eq!(solve(js).as_deref(), Some("8"));
        assert_eq!(solve(&js.replace("(7)", "(12)")).as_deref(), Some("12"));
        assert_eq!(solve("What does the following Python function return for gap(4, 13)?\n```python\ndef gap(a,b):\n    return abs(a-b)\n```\nAnswer only.").as_deref(),Some("9"));
        assert_eq!(
            solve("What does this JS code log? Output only.\nconsole.log(-7 % 2 === -1);")
                .as_deref(),
            Some("true")
        );
    }

    #[test]
    fn bounded_programs() {
        for (prompt,expected) in [
            ("Predict the output of the following Python program. Supply just the integer.\nxs=[5,3,2,8]; total=0\nfor n in xs:\n  if n % 2: continue\n  total += n*n\nprint(total)", "68"),
            ("In Python, what is the final value of items? Give a JSON array only.\nitems=[7,2]\ncopy=items[:]\nalias=items\nalias.extend([5,1])\ncopy.reverse()\nitems[-1] *= 4\nalias.sort()", "[2, 4, 5, 7]"),
            ("Evaluate the following Python expression. Return only the resulting list as JSON.\n[x*y for x in [1,3,4] for y in range(3) if x+y>4]", "[6, 4, 8]"),
            ("What single word does this Python program print? No quotes or commentary.\nlabels=['pear','fig','kiwi']\nprint(sorted(labels,key=len)[1].upper())","PEAR"),
            ("What is printed by this Python snippet? Just the text.\nprint(','.join(x.split('.')[0] for x in ['red.csv','blue.rb']))","red,blue"),
            ("What will this JavaScript program log? Return only the number.\nlet a=[8,3,2,6]; console.log(a.filter(v=>v>3).map(n=>n-1).reduce((a,b)=>a*b,2));","70"),
            ("In JS, what is the final value of a? Just the JSON array.\nconst a=[1,4,2]; const b=a; let old=a.splice(-2,1,5,6); b.unshift(old[0]);","[4, 1, 5, 6, 2]"),
            ("JavaScript: const words=['rain','day','inbox']; console.log(words.map((word,i)=>word[i]).join('-'));\nReply with the text alone.","r-a-b"),
            ("Python: print(sum(n if n%2 else -n for n in range(7))) Output only.","-3"),
        ] {
            assert_eq!(solve(prompt).as_deref(),Some(expected),"{prompt}");
        }
    }

    #[test]
    fn programs_fail_closed() {
        for code in [
            "x=[1,2]\ny=x\nfor i in x:\n    y.append(i)\nprint(x)",
            "x=0\nfor n in range(10):\n    if n>=0: continue\n    unknown()\nprint(x)",
            "x=9223372036854775807; x+=1; print(x)",
            "x=[9223372036854775807]; x[0] *= 5; print(x)",
            "print(sum(x for x in [9223372036854775807,1]))",
            "print('s'*9223372036854775807)",
            "print([x for x in range(256) for y in range(256) if y == 254])",
            "print([1,2]*1000)",
            "print([x for x in range(257)])",
            "print([0][-9223372036854775807])",
            "a=[1]; a.append(a); print(a)",
            "print(''.join(['Ta','sK']))",
            "print(['BeYoNd'])",
            "print([x for x in __import__('sys')])",
            "print([1,2,3]); import os",
        ] {
            assert_eq!(python(code), None, "{code}");
        }
        for prompt in [
            "Determine the JS value of x after the splice. Just the JSON array.\nlet x=[0,2,1]; x.splice(0,1); x.push(4);",
            "What is the value of n after the loop? Integer only.\nn=0\nfor x in range(4):\n    n+=x\nn+=1",
            "JS: const v=1; v+=2; console.log(v); Output only.",
            "JS: const v=[1]; console.log(v.map(() => unknown())[0]); Output only.",
            "JS: console.log([2,3].reduce((a,b)=>a*b,9007199254740991)); Answer only.",
            "JS: console.log([3,2][-1]); Reply with the number alone.",
            "JS: let v=[3,1]; console.log(v); Output only.",
            "JS: const a=[1]; console.log(a.map(x=>eval(x))[0]); Answer only.",
            "JS: console.log(['Ta','sk'].join('')); Output only.",
            "In Python, what is the final value of x? Just the JSON array.\nx=2",
            "Evaluate the following Python expression. Answer only. Also explain why.\n3+2",
            "What does this JS code output? Just the number.\nPython: print(7)",
            "In Python, what is the final value of s? Return only the number.\ns=2\nz=undefined",
        ] {
            assert_eq!(solve(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn reject_unsupported_or_ambiguous() {
        for prompt in [
            "What does this Python code print?\nprint(4)",
            "What does this Python code print? Output only. Then explain.\nprint(4)",
            "What does this JS code print? Output only.\nprint(4)",
            "What does this Python code print? Only the number.\nprint([4])",
            "What does this Python code print? Output only JSON.\nprint(4)",
            "What does this JS function return for f(9)? Output only.\nfunction g(x){return x;}",
            "What does this JS function return for f(9)? Output only.\nfunction f(x){return\nx;}",
            "What does this JS function return for f(9)? Output only.\nfunction f(x){return x++ + 1;}",
            "What does this JS function return for f(9)? Output only.\nfunction f(x){return 1 ? x : eval(x);}",
            "What does this JS code log? Output only.\nconsole.log(9007199254740991 + 1)",
            "What does this JS code log? Output only.\nconsole.log(-4 % 2)",
            "What does this Python code print? Output only.\nx=1\r + 2\nprint(x)",
        ] {
            assert_eq!(solve(prompt),None,"{prompt}");
        }
        for code in [
            "print(7)\nExplain.",
            "print(1)+ (2)",
            "print(__import__('os'))",
            "print(1)\nprint(2)",
            "if = 2\nprint(if)",
            "len = 9\nprint(len([1]))",
            "print(set([1,2]))",
            "print(3/2)",
            "print([2][-2])",
            "print([1][::0])",
            "print(3==3==3)",
            "print(3//0)",
            "print(1 + 9223372036854775807)",
            "print(2**2000000)",
            "print(sum(range(999999999)))",
        ] {
            assert_eq!(python(code), None, "{code}");
        }
        assert_eq!(
            python(&format!("print({}1{})", "(".repeat(60), ")".repeat(60))),
            None
        );
        assert_eq!(python(&format!("print({}1)", "1+".repeat(500))), None);
    }
}
