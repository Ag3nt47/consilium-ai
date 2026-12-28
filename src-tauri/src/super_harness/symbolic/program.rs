//! Trace a small, non-recursive pseudocode language. The interpreter only
//! knows checked signed arithmetic, scalar variables, arrays, and stacks.
//! A separate operation budget bounds nested, empty and nonterminating loops.
use super::unique;
use std::collections::BTreeMap;

#[path = "choices.rs"]
mod choices;
#[path = "tree.rs"]
mod tree;

fn ident(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
        && !s.as_bytes()[0].is_ascii_digit()
}

fn numbers(text: &str) -> Option<Vec<i32>> {
    let rest = text.strip_prefix('[')?.strip_suffix(']')?;
    let values = rest
        .split(',')
        .map(|x| x.trim().parse::<i32>().ok())
        .collect::<Option<Vec<_>>>()?;
    (values.len() <= 256).then_some(values)
}

#[derive(Debug, PartialEq)]
enum Expr<'a> {
    Constant(i32),
    Var(&'a str),
    Index(&'a str, Box<Self>),
    Top(&'a str),
    Pop(&'a str),
    Nonempty(&'a str),
    Binary(&'a str, Box<Self>, Box<Self>),
}

struct Parser<'a> {
    tokens: Vec<&'a str>,
    pos: usize,
}
impl<'a> Parser<'a> {
    fn new(mut text: &'a str) -> Option<Self> {
        let mut tokens = Vec::new();
        while !text.trim().is_empty() {
            text = text.trim_start();
            if tokens.len() >= 48 || !text.is_ascii() {
                return None;
            }
            let end = if ["==", "!=", "<=", ">="]
                .iter()
                .any(|prefix| text.starts_with(prefix))
            {
                2
            } else {
                text.bytes()
                    .take_while(|c| *c == b'_' || c.is_ascii_alphanumeric())
                    .count()
                    .max(1)
            };
            tokens.push(&text[..end]);
            text = &text[end..];
        }
        Some(Self { tokens, pos: 0 })
    }
    fn take(&mut self) -> Option<&'a str> {
        let value = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(*value)
    }
    fn eat(&mut self, value: &str) -> bool {
        if self.tokens.get(self.pos) == Some(&value) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn parse(&mut self, min: u8, depth: u8) -> Option<Expr<'a>> {
        if depth > 16 {
            return None;
        }
        let f = self.take()?;
        let mut e = if f == "(" {
            let inner = self.parse(1, depth + 1)?;
            self.eat(")").then_some(inner)?
        } else if f == "-" {
            let x = self.take()?.parse::<i32>().ok()?;
            Expr::Constant(x.checked_neg()?)
        } else if let Ok(n) = f.parse::<i32>() {
            Expr::Constant(n)
        } else if !ident(f) {
            return None;
        } else if self.eat("[") {
            let index = self.parse(1, depth + 1)?;
            if !self.eat("]") {
                return None;
            }
            Expr::Index(f, Box::new(index))
        } else if self.eat(".") {
            let method = self.take()?;
            if !self.eat("(") || !self.eat(")") {
                return None;
            }
            match method {
                "top" | "peek" => Expr::Top(f),
                "pop" => Expr::Pop(f),
                _ => return None,
            }
        } else if self.eat("is") {
            if !self.eat("not") || !self.eat("empty") {
                return None;
            }
            Expr::Nonempty(f)
        } else if self.eat("(") {
            if !matches!(f, "min" | "max") {
                return None;
            }
            let left = self.parse(1, depth + 1)?;
            if !self.eat(",") {
                return None;
            }
            let right = self.parse(1, depth + 1)?;
            if !self.eat(")") {
                return None;
            }
            Expr::Binary(f, Box::new(left), Box::new(right))
        } else {
            Expr::Var(f)
        };
        while let Some(&op) = self.tokens.get(self.pos) {
            let prec = match op {
                "and" => 1,
                "==" | "!=" | "<" | ">" | "<=" | ">=" => 2,
                "+" | "-" => 3,
                "*" => 4,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            let rhs = self.parse(prec + 1, depth + 1)?;
            e = Expr::Binary(op, Box::new(e), Box::new(rhs));
        }
        Some(e)
    }
}

fn expression(s: &str) -> Option<Expr<'_>> {
    let mut p = Parser::new(s)?;
    let e = p.parse(1, 0)?;
    (p.pos == p.tokens.len()).then_some(e)
}

#[derive(Default)]
struct State<'a> {
    scalars: BTreeMap<&'a str, i32>,
    arrays: BTreeMap<&'a str, Vec<i32>>,
    operations: usize,
}

impl<'a> State<'a> {
    fn tick(&mut self) -> Option<()> {
        self.operations += 1;
        (self.operations <= 50_000).then_some(())
    }
    fn read(&mut self, expr: &Expr<'a>) -> Option<i32> {
        self.tick()?;
        match expr {
            Expr::Constant(n) => Some(*n),
            Expr::Var(name) => self.scalars.get(name).copied(),
            Expr::Index(a, index) => {
                let i = usize::try_from(self.read(index)?).ok()?;
                self.arrays.get(a)?.get(i).copied()
            }
            Expr::Top(a) => self.arrays.get(a)?.last().copied(),
            Expr::Pop(a) => self.arrays.get_mut(a)?.pop(),
            Expr::Nonempty(a) => Some(i32::from(!self.arrays.get(a)?.is_empty())),
            Expr::Binary(op, a, b) => {
                let x = self.read(a)?;
                if *op == "and" && x == 0 {
                    return Some(0);
                }
                let y = self.read(b)?;
                match *op {
                    "and" => Some(y),
                    "min" => Some(x.min(y)),
                    "max" => Some(x.max(y)),
                    "+" => x.checked_add(y),
                    "-" => x.checked_sub(y),
                    "*" => x.checked_mul(y),
                    "==" => Some(i32::from(x == y)),
                    "!=" => Some(i32::from(x != y)),
                    "<" => Some(i32::from(x < y)),
                    ">" => Some(i32::from(x > y)),
                    "<=" => Some(i32::from(x <= y)),
                    ">=" => Some(i32::from(x >= y)),
                    _ => None,
                }
            }
        }
    }
    fn update(&mut self, left: &Expr<'a>, op: &str, right: &Expr<'a>) -> Option<()> {
        let rhs = self.read(right)?;
        let result = match op {
            "=" => rhs,
            "+=" => self.read(left)?.checked_add(rhs)?,
            "-=" => self.read(left)?.checked_sub(rhs)?,
            "*=" => self.read(left)?.checked_mul(rhs)?,
            _ => return None,
        };
        match left {
            Expr::Var(name) if !self.arrays.contains_key(name) => {
                self.scalars.insert(name, result);
            }
            Expr::Index(a, index) => {
                let i = usize::try_from(self.read(index)?).ok()?;
                *self.arrays.get_mut(a)?.get_mut(i)? = result;
            }
            _ => return None,
        }
        Some(())
    }
    fn run(&mut self, statements: &[Stmt<'a>]) -> Option<()> {
        for statement in statements {
            self.tick()?;
            match statement {
                Stmt::Assign(lhs, op, rhs) => self.update(lhs, op, rhs)?,
                Stmt::Array(name, values) => {
                    if self.scalars.contains_key(name) {
                        return None;
                    }
                    self.arrays.insert(name, values.clone());
                }
                Stmt::Push(name, expr) => {
                    let number = self.read(expr)?;
                    let stack = self.arrays.get_mut(name)?;
                    if stack.len() >= 256 {
                        return None;
                    }
                    stack.push(number);
                }
                Stmt::Loop(variable, range, body) => {
                    if self.arrays.contains_key(variable) {
                        return None;
                    }
                    let items = match range {
                        Iter::Sequence(name) => self.arrays.get(name)?.clone(),
                        Iter::Through(a, b) => {
                            if b.checked_sub(*a)? >= 1024 {
                                return None;
                            }
                            (*a..=*b).collect()
                        }
                    };
                    for x in items {
                        self.tick()?;
                        self.scalars.insert(variable, x);
                        self.run(body)?;
                    }
                }
                Stmt::While(test, body) => {
                    while self.read(test)? != 0 {
                        self.run(body)?;
                    }
                }
                Stmt::Counted(init, test, step, body) => {
                    self.run(std::slice::from_ref(init))?;
                    while self.read(test)? != 0 {
                        self.run(body)?;
                        self.run(std::slice::from_ref(step))?;
                    }
                }
            }
        }
        Some(())
    }
}
enum Iter<'a> {
    Sequence(&'a str),
    Through(i32, i32),
}
enum Stmt<'a> {
    Assign(Expr<'a>, &'a str, Expr<'a>),
    Array(&'a str, Vec<i32>),
    Push(&'a str, Expr<'a>),
    Loop(&'a str, Iter<'a>, Vec<Self>),
    While(Expr<'a>, Vec<Self>),
    Counted(Box<Self>, Expr<'a>, Box<Self>, Vec<Self>),
}

fn assignment(line: &str) -> Option<Stmt<'_>> {
    if let Some((name, arg)) = line.split_once(".push(") {
        if !ident(name) {
            return None;
        }
        return Some(Stmt::Push(name, expression(arg.strip_suffix(')')?)?));
    }
    for op in ["+=", "-=", "*=", "="] {
        if let Some((target, source)) = line.split_once(op) {
            let lhs = target.trim();
            let rhs = source.trim();
            if rhs == "empty stack" || rhs.starts_with('[') {
                if op != "=" || !ident(lhs) {
                    return None;
                }
                return Some(Stmt::Array(
                    lhs,
                    if rhs == "empty stack" {
                        Vec::new()
                    } else {
                        numbers(rhs)?
                    },
                ));
            }
            return Some(Stmt::Assign(expression(lhs)?, op, expression(rhs)?));
        }
    }
    None
}

fn block<'a>(lines: &[&'a str], depth: u8) -> Option<Vec<Stmt<'a>>> {
    if depth > 8 {
        return None;
    }
    let indent = |s: &str| s.len() - s.trim_start().len();
    let base = indent(lines.first()?);
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if indent(lines[i]) != base {
            return None;
        }
        let current = lines[i].trim();
        i += 1;
        if let Some(header) = current.strip_suffix(':') {
            let start = i;
            while i < lines.len() && indent(lines[i]) > base {
                i += 1;
            }
            let body = block(&lines[start..i], depth + 1)?;
            if let Some(test) = header.strip_prefix("while ") {
                out.push(Stmt::While(expression(test)?, body));
            } else {
                let (var, source) = header.strip_prefix("for ")?.split_once(' ')?;
                if !ident(var) {
                    return None;
                }
                let iter = if let Some(name) = source.strip_prefix("in ") {
                    if !ident(name) {
                        return None;
                    }
                    Iter::Sequence(name)
                } else {
                    let (a, b) = source.strip_prefix("from ")?.split_once(" through ")?;
                    Iter::Through(a.parse().ok()?, b.parse().ok()?)
                };
                out.push(Stmt::Loop(var, iter, body));
            }
        } else {
            out.push(assignment(current)?);
        }
    }
    Some(out)
}

fn trace_query(intro: &str, lines: &[&str]) -> Option<String> {
    let mut state = State::default();
    if let Some(q) = rule!(
        r"(?:in (?:this|the) (?:disjoint[- ]set forest|union[- ",
        r"]find|array), )?what is ([a-z_][a-z0-9_]*) after ",
        r"([a-z_][a-z0-9_]*)\(([0-9]+)\)\? ",
        r"(?:follow the pseudocode literally\. )?(?:use zero-based ",
        r"indices\. )?(?:return|give|output) (?:only |just )?(?:a |the ",
        r")?json array(?: only)?"
    )
    .captures(intro)
    {
        // Bind one non-recursive function parameter, run the full body, then
        // project the explicitly named array. Reject unknown callers/scopes.
        let (def, decl) = lines
            .iter()
            .enumerate()
            .find(|(_, line)| line.ends_with("):"))?;
        let decl = decl.strip_prefix("def ").unwrap_or(decl);
        let (name, arg) = decl.strip_suffix("):")?.split_once('(')?;
        if !ident(arg) || name != &q[2] || lines.last()?.trim() != format!("{name}({})", &q[3]) {
            return None;
        }
        let statements = lines.get(def + 1..lines.len().checked_sub(1)?)?;
        let (ret, body) = statements.split_last()?;
        if !ret.starts_with(' ')
            || !ret.trim().starts_with("return ")
            || body.iter().any(|line| !line.starts_with(' '))
        {
            return None;
        }
        state.run(&block(&lines[..def], 0)?)?;
        if state.scalars.contains_key(arg) || state.arrays.contains_key(arg) {
            return None;
        }
        state.scalars.insert(arg, q[3].parse().ok()?);
        state.run(&block(body, 0)?)?;
        state.read(&expression(ret.trim().strip_prefix("return ")?)?)?;
        return Some(format!("{:?}", state.arrays.get(&q[1])?));
    }
    if let Some(q) = rule!(
        r"(?:i'm checking (?:a |an |the )?[a-z -]+ algorithm\. ",
        r")?(?:trace|simulate|run) (?:this|the) ",
        r"(?:pseudocode|program|algorithm|code) and ",
        r"(?:return|give|output) (?:only |just )?([a-z_][a-z0-9_]*) as ",
        r"(?:a |an )?json array(?: only)?(?:\. indexing starts at zero)?"
    )
    .captures(intro)
    {
        state.run(&block(lines, 0)?)?;
        return Some(format!("{:?}", state.arrays.get(&q[1])?));
    }
    if rule!(
        r"(?:(?:this|the) (?:dynamic program|algorithm|pseudocode|",
        r"function) (?:chooses|selects|finds|computes) [a-z -]+\. )?",
        r"what (?:value|integer|number) does (?:it|this|the program|the ",
        r"algorithm) return\? (?:answer|give|reply|return|output)(?: ",
        r"with)? (?:only |just )?(?:the )?(?:integer|value|number)(?: ",
        r"only)?"
    )
    .is_match(intro)
    {
        let (ret, lines) = lines.split_last()?;
        if ret.starts_with(' ') {
            return None;
        }
        state.run(&block(lines, 0)?)?;
        return Some(
            state
                .read(&expression(ret.strip_prefix("return ")?)?)?
                .to_string(),
        );
    }
    let q = rule!(
        r"(?:(?:my|our|this|the) [a-z -]+ (?:on|uses) this c loop\. ",
        r")?(?:in c, )?what (?:decimal |integer )?value is in ",
        r"([a-z_][a-z0-9_]*) ",
        r"(?:when|after) (?:both |the |all )?loops? ",
        r"(?:finish|end|complete)\? (?:just |only ",
        r")?(?:give|return|output|reply with) (?:only )?(?:the ",
        r")?(?:integer|number|value)(?: only)?"
    )
    .captures(intro)?;
    let mut offset = 0;
    let mut outer = Vec::new();
    let ast = c_block(lines, &mut offset, 0, &mut outer)?;
    if offset != lines.len() || !outer.contains(&&q[1]) {
        return None;
    }
    state.run(&ast)?;
    Some(state.scalars.get(&q[1])?.to_string())
}

fn c_expression(expr: &Expr<'_>, vars: &[&str]) -> bool {
    match expr {
        Expr::Constant(_) => true,
        Expr::Var(name) => vars.contains(name),
        Expr::Binary(op, lhs, rhs) => {
            !matches!(*op, "min" | "max" | "and")
                && c_expression(lhs, vars)
                && c_expression(rhs, vars)
        }
        _ => false,
    }
}

fn c_declaration<'a>(code: &'a str, vars: &mut Vec<&'a str>) -> Option<(&'a str, Stmt<'a>)> {
    let stmt = assignment(code)?;
    let Stmt::Assign(Expr::Var(name), "=", value) = &stmt else {
        return None;
    };
    if vars.contains(name) || !c_expression(value, vars) {
        return None;
    }
    vars.push(name);
    Some((name, stmt))
}

// C subset: signed int scalars, explicit braces and one statement per line.
// Require declarations before use, no shadowing or pointer operations.
fn c_block<'a>(
    lines: &[&'a str],
    offset: &mut usize,
    depth: u8,
    vars: &mut Vec<&'a str>,
) -> Option<Vec<Stmt<'a>>> {
    if depth > 6 {
        return None;
    }
    let mut out = Vec::new();
    while *offset < lines.len() {
        let line = lines[*offset].trim();
        *offset += 1;
        if line == "}" {
            return (depth > 0 && !out.is_empty()).then_some(out);
        }
        if let Some(parts) = line
            .strip_prefix("for")
            .and_then(|s| s.trim_start().strip_prefix('('))
        {
            let inside = parts.strip_suffix('{')?.trim_end().strip_suffix(')')?;
            let tokens = inside.split(';').map(str::trim).collect::<Vec<_>>();
            let [init, test, step] = tokens.as_slice() else {
                return None;
            };
            let (var, init) = c_declaration(init.strip_prefix("int ")?, vars)?;
            let test = expression(test)?;
            if !c_expression(&test, vars) {
                return None;
            }
            let step = if step.strip_suffix("++") == Some(var)
                || step.strip_prefix("++") == Some(var)
            {
                Stmt::Assign(Expr::Var(var), "+=", Expr::Constant(1))
            } else {
                let change = assignment(step)?;
                if !matches!(&change, Stmt::Assign(Expr::Var(name), _, rhs) if *name == var && c_expression(rhs, vars))
                {
                    return None;
                }
                change
            };
            let body = c_block(lines, offset, depth + 1, &mut vars.clone())?;
            vars.pop();
            out.push(Stmt::Counted(Box::new(init), test, Box::new(step), body));
        } else {
            let code = line.strip_suffix(';')?;
            let stmt = if let Some(declaration) = code.strip_prefix("int ") {
                c_declaration(declaration, vars)?.1
            } else {
                let statement = assignment(code)?;
                if !matches!(&statement, Stmt::Assign(Expr::Var(name), _, rhs) if vars.contains(name) && c_expression(rhs, vars))
                {
                    return None;
                }
                statement
            };
            out.push(stmt);
        }
    }
    (depth == 0 && !out.is_empty()).then_some(out)
}

pub(super) fn solve(intro: &str, body: &str) -> Option<String> {
    if body.contains('\t') || body.contains('\r') && body.replace("\r\n", "\n").contains('\r') {
        return None;
    }
    let lines: Vec<_> = body
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() || lines.len() > 96 {
        return None;
    }
    if body.contains("___") {
        return choices::solve(intro, &lines);
    }
    if body.contains("insert(") {
        return tree::solve(intro, &lines);
    }
    let intro_lower = intro.to_ascii_lowercase();
    if !(intro_lower.contains("json array")
        || intro_lower.contains("integer")
        || intro_lower.contains("return?")
        || intro_lower.contains("loop"))
    {
        return None;
    }
    trace_query(intro, &lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_interpretation_and_indexing() {
        let q = "Trace this pseudocode and return only data as a JSON array";
        assert_eq!(
            solve(
                q,
                "data = [0,1,2]\nfor i from 0 through 2:\n  data[i] = max(i * 4,1)"
            )
            .as_deref(),
            Some("[1, 4, 8]")
        );
        for broken in [
            "while 1:\n   x = 0",
            "data[3] = 4",
            "data[-1] = 2",
            "data[0] = 50000*50000",
            "x = eval(data)",
            "data[0] = bad.pop()",
        ] {
            assert!(solve(q, &format!("data = [1,2]\n{broken}")).is_none());
        }
    }
    #[test]
    fn scalar_and_loop_programs() {
        let q = "What value does the algorithm return? Give only the integer";
        let source =
            "scores = [2,4,10]\ntotal = 0\nfor s in scores:\n  total += 2 * s\nreturn total";
        assert_eq!(solve(q, source).as_deref(), Some("32"));
        let q = "In C, what value is in hits when the loops finish? Return only the number";
        let c = "int hits = 1;\nfor (int k=0; k<4; k++) {\n  hits += k;\n}";
        assert_eq!(solve(q, c).as_deref(), Some("7"));
        assert_eq!(solve(&q.replace("hits", "k"), c), None);
        assert_eq!(solve(q, &format!("{c}\nhits += k;")), None);
        assert_eq!(solve(q, &c.replace("hits += k", "hits += missing")), None);
        assert_eq!(solve(q, &c.replace("k++", "k += 0")), None);
        assert_eq!(solve(q, &c.replace("hits += k", "hits *= 1000000")), None);
    }
}
