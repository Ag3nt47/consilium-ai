//! Finite, in-memory queries against a single table supplied in the prompt.
//! `/table where paid=true | group by team sum amount | sort sum desc | json`
//! The next line begins a CSV with headers or a JSON array of flat objects.
//! Column names ignore ASCII case. String values compare exactly. Pipeline
//! sorts are stable and groups and unique rows keep first-seen order.
use regex::Regex;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const MAX_ROWS: usize = 512;
const MAX_COLS: usize = 32;
const SCALE: i128 = 1_000_000_000;

// Keep decimal sums exact. Don't interpret product codes like 001 as numbers.
fn decimal(s: &str) -> Option<i128> {
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
        Some(_) => return None,
        None => (unsigned, ""),
    };
    if whole.is_empty()
        || whole.len() > 24
        || whole.len() > 1 && whole.starts_with('0')
        || fraction.len() > 9
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let mut value = whole.parse::<i128>().ok()? * SCALE;
    if !fraction.is_empty() {
        value += fraction.parse::<i128>().ok()? * 10i128.pow(9 - fraction.len() as u32);
    }
    Some(if s.starts_with('-') { -value } else { value })
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
enum Cell {
    Number(i128),
    Bool(bool),
    Text(String),
}

impl Cell {
    fn plain(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Bool(b) => b.to_string(),
            Self::Number(n) if n % SCALE == 0 => (n / SCALE).to_string(),
            Self::Number(n) => {
                let sign = if *n < 0 { "-" } else { "" };
                let n = n.abs();
                format!("{sign}{}.{:09}", n / SCALE, n % SCALE)
                    .trim_end_matches('0')
                    .to_owned()
            }
        }
    }

    fn json(&self) -> Option<String> {
        match self {
            Self::Text(s) => serde_json::to_string(s).ok(),
            _ => Some(self.plain()),
        }
    }

    fn text(s: String) -> Option<Self> {
        (s.len() <= 256 && !s.chars().any(char::is_control)).then_some(Self::Text(s))
    }
}

type Row = Vec<Cell>;

struct Table {
    names: Vec<String>,
    rows: Vec<Row>,
}

fn valid_names(names: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    (1..=MAX_COLS).contains(&names.len())
        && names.iter().all(|s| {
            (1..=48).contains(&s.len())
                && !s.as_bytes()[0].is_ascii_digit()
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && seen.insert(s.to_ascii_lowercase())
        })
}

// One physical line per CSV record. Only doubled quotes escape a literal quote.
pub(super) fn fields(mut line: &str) -> Option<Vec<String>> {
    let mut row = Vec::new();
    loop {
        if row.len() == MAX_COLS {
            return None;
        }
        line = line.trim_start();
        if let Some(mut rest) = line.strip_prefix('"') {
            let mut field = String::new();
            loop {
                let (part, after) = rest.split_once('"')?;
                field.push_str(part);
                if let Some(tail) = after.strip_prefix('"') {
                    field.push('"');
                    rest = tail;
                } else {
                    line = after.trim_start();
                    break;
                }
            }
            row.push(field);
        } else {
            let end = line.find(',').unwrap_or(line.len());
            let field = line[..end].trim_end();
            if field.contains('"') {
                return None;
            }
            row.push(field.to_string());
            line = &line[end..];
        }
        if line.is_empty() {
            return Some(row);
        }
        line = line.strip_prefix(',')?;
    }
}

fn csv(data: &str) -> Option<Table> {
    let mut lines = data.lines();
    let names = fields(lines.next()?)?;
    if !valid_names(&names) {
        return None;
    }
    let mut rows = Vec::new();
    for line in lines {
        let fields = fields(line)?;
        if fields.len() != names.len() || rows.len() == MAX_ROWS {
            return None;
        }
        let row = fields
            .into_iter()
            .map(|s| {
                if let Some(n) = decimal(&s) {
                    Some(Cell::Number(n))
                } else {
                    Cell::text(s)
                }
            })
            .collect::<Option<Row>>()?;
        rows.push(row);
    }
    Some(Table { names, rows })
}

// Decode strings with serde_json. Reading scalar tokens directly lets us
// reject duplicate keys and avoid rounding numbers through a floating point.
fn quoted(input: &mut &str) -> Option<String> {
    let mut stream = serde_json::Deserializer::from_str(input).into_iter::<String>();
    let s = stream.next()?.ok()?;
    *input = input[stream.byte_offset()..].trim_start();
    Some(s)
}

fn json_cell(input: &mut &str) -> Option<Cell> {
    if input.starts_with('"') {
        return Cell::text(quoted(input)?);
    }
    let end = input.find([',', '}'])?;
    let raw = input[..end].trim_end();
    *input = &input[end..];
    match raw {
        "true" => Some(Cell::Bool(true)),
        "false" => Some(Cell::Bool(false)),
        _ => Some(Cell::Number(decimal(raw)?)),
    }
}

fn json(mut input: &str) -> Option<Table> {
    input = input.strip_prefix('[')?.trim_start();
    let mut names = Vec::new();
    let mut rows = Vec::new();
    loop {
        input = input.strip_prefix('{')?.trim_start();
        if rows.len() == MAX_ROWS {
            return None;
        }
        let mut map = BTreeMap::new();
        loop {
            if map.len() == MAX_COLS {
                return None;
            }
            let name = quoted(&mut input)?;
            input = input.strip_prefix(':')?.trim_start();
            let value = json_cell(&mut input)?;
            if rows.is_empty() {
                names.push(name.clone());
            }
            if map.insert(name, value).is_some() {
                return None;
            }
            if let Some(rest) = input.strip_prefix('}') {
                input = rest.trim_start();
                break;
            }
            input = input.strip_prefix(',')?.trim_start();
        }
        if names.len() != map.len() || rows.is_empty() && !valid_names(&names) {
            return None;
        }
        rows.push(
            names
                .iter()
                .map(|key| map.remove(key))
                .collect::<Option<Row>>()?,
        );
        if input == "]" {
            return Some(Table { names, rows });
        }
        input = input.strip_prefix(',')?.trim_start();
    }
}

struct Words<'a>(&'a [&'a str]);

impl<'a> Words<'a> {
    fn pop(&mut self) -> Option<&'a str> {
        let (&word, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(word)
    }

    fn eat(&mut self, phrase: &str) -> bool {
        let mut rest = self.0.iter();
        for word in phrase.split_ascii_whitespace() {
            if !rest.next().is_some_and(|s| s.eq_ignore_ascii_case(word)) {
                return false;
            }
        }
        self.0 = rest.as_slice();
        true
    }

    fn any(&mut self, phrases: &[&str]) -> bool {
        phrases.iter().any(|s| self.eat(s))
    }

    fn done(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }

    fn size(&mut self) -> Option<usize> {
        let k = self.pop()?.parse().ok()?;
        (1..=MAX_ROWS).contains(&k).then_some(k)
    }
}

fn tokens(query: &str) -> Option<Vec<&str>> {
    // Every byte must be part of a token or whitespace, even after a valid query.
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"^[[:space:]]*("[^"]*"|'[^']*'|-?[0-9]+\.[0-9]+|[-a-zA-Z0-9_]+|<=|>=|!=|==|[<>=,.?|])"#).unwrap()
    });
    let mut words = Vec::new();
    let mut tail = query.trim_end();
    while !tail.is_empty() {
        if words.len() == 192 {
            return None;
        }
        let m = TOKEN.captures(tail)?.get(1)?;
        words.push(m.as_str());
        tail = &tail[m.end()..];
    }
    Some(words)
}

impl Table {
    fn validate(&self) -> Option<()> {
        let first = self.rows.first()?;
        for row in &self.rows {
            for (cell, sample) in row.iter().zip(first) {
                if std::mem::discriminant(cell) != std::mem::discriminant(sample) {
                    return None;
                }
            }
        }
        Some(())
    }

    fn column(&self, word: &str) -> Option<usize> {
        self.names.iter().position(|s| s.eq_ignore_ascii_case(word))
    }

    fn noun(&self, word: &str) -> Option<usize> {
        self.column(word)
            .or_else(|| self.column(word.strip_suffix(['s', 'S'])?))
    }

    fn filter(&mut self, q: &mut Words<'_>, english: bool) -> Option<()> {
        // Later predicates still need the column types if the first excludes every row.
        let sample = self.rows.first()?.clone();
        loop {
            let i = self.column(q.pop()?)?;
            let is = q.eat("is");
            let op = if q.any(&[">=", "at least", "greater than or equal to"]) {
                ">="
            } else if q.any(&["<=", "at most", "less than or equal to"]) {
                "<="
            } else if q.any(&[">", "above", "greater than", "over"]) {
                ">"
            } else if q.any(&["<", "below", "less than", "under"]) {
                "<"
            } else if q.any(&["!=", "not equal to"]) || is && q.eat("not") {
                "!="
            } else if q.any(&["=", "==", "equals", "equal to"]) || is {
                "="
            } else {
                return None;
            };
            let value = q.pop()?;
            let literal = if value.starts_with(['\'', '"']) {
                &value[1..value.len() - 1]
            } else {
                // In prose "is missing" may ask about absent data. Only a
                // quoted string or an explicit pipeline makes it a literal.
                if self.column(value).is_some()
                    || !value.bytes().any(|c| c.is_ascii_alphanumeric())
                    || english
                        && [
                            "blank",
                            "empty",
                            "missing",
                            "null",
                            "nonempty",
                            "nonblank",
                            "non-empty",
                            "non-blank",
                            "set",
                            "unset",
                            "present",
                            "absent",
                        ]
                        .iter()
                        .any(|s| value.eq_ignore_ascii_case(s))
                {
                    return None;
                }
                value
            };
            let target = match &sample[i] {
                Cell::Number(_) => Cell::Number(decimal(literal)?),
                Cell::Bool(_) => Cell::Bool(literal.parse().ok()?),
                Cell::Text(_) => Cell::text(literal.to_owned())?,
            };
            if !matches!(target, Cell::Number(_)) && !matches!(op, "=" | "!=") {
                return None;
            }
            self.rows.retain(|r| match op {
                "=" => r[i] == target,
                "!=" => r[i] != target,
                "<" => r[i] < target,
                "<=" => r[i] <= target,
                ">" => r[i] > target,
                _ => r[i] >= target,
            });
            let tail = q.0;
            if !q.eat("and") || !q.0.first().is_some_and(|w| self.column(w).is_some()) {
                q.0 = tail;
                return Some(());
            }
        }
    }

    fn project(&mut self, columns: &[usize]) -> Option<()> {
        self.names = columns.iter().map(|&i| self.names[i].clone()).collect();
        if !valid_names(&self.names) {
            return None;
        }
        for row in &mut self.rows {
            *row = columns.iter().map(|&i| row[i].clone()).collect();
        }
        Some(())
    }

    fn unique(&mut self) {
        let mut seen = BTreeSet::new();
        self.rows.retain(|row| seen.insert(row.clone()));
    }

    // Group order follows the first matching row. No implicit sorting.
    fn aggregate(&mut self, key: Option<usize>, sum: Option<usize>) -> Option<()> {
        let mut names = Vec::new();
        if let Some(k) = key {
            names.push(self.names[k].clone());
        }
        names.push(if sum.is_some() { "sum" } else { "count" }.into());
        if !valid_names(&names) || sum.is_some() && self.rows.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        let mut groups = BTreeMap::new();
        if key.is_none() {
            rows.push(vec![Cell::Number(0)]);
        }
        for row in &self.rows {
            let index = if let Some(k) = key {
                *groups.entry(&row[k]).or_insert_with(|| {
                    rows.push(vec![row[k].clone(), Cell::Number(0)]);
                    rows.len() - 1
                })
            } else {
                0
            };
            let add = if let Some(i) = sum {
                let Cell::Number(n) = row[i] else { return None };
                n
            } else {
                SCALE
            };
            let Cell::Number(total) = rows[index].last_mut()? else {
                return None;
            };
            *total = total.checked_add(add)?;
        }
        self.names = names;
        self.rows = rows;
        Some(())
    }

    fn sort_keys(&self, q: &mut Words<'_>, descending: bool) -> Option<Vec<(usize, bool)>> {
        let mut keys = Vec::new();
        loop {
            let column = self.column(q.pop()?)?;
            if keys.iter().any(|&(i, _)| i == column) {
                return None;
            }
            let reverse = if q.any(&[
                "in descending order",
                "descending order",
                "descending",
                "desc",
                "highest to lowest",
            ]) {
                true
            } else if q.any(&[
                "in ascending order",
                "ascending order",
                "ascending",
                "asc",
                "lowest to highest",
            ]) {
                false
            } else {
                keys.is_empty() && descending
            };
            keys.push((column, reverse));
            let tail = q.0;
            if q.eat(",") {
                q.eat("then");
            } else if !q.eat("then") {
                break;
            }
            q.eat("by");
            if !q.0.first().is_some_and(|w| self.column(w).is_some()) {
                q.0 = tail;
                break;
            }
        }
        Some(keys)
    }

    fn sort(&mut self, keys: &[(usize, bool)], limit: Option<usize>, strict: bool) -> Option<()> {
        let compare = |a: &Row, b: &Row| {
            for &(i, desc) in keys {
                let order = match (&a[i], &b[i]) {
                    (Cell::Text(a), Cell::Text(b)) if strict => a
                        .bytes()
                        .map(|c| c.to_ascii_lowercase())
                        .cmp(b.bytes().map(|c| c.to_ascii_lowercase())),
                    (a, b) => a.cmp(b),
                };
                if !order.is_eq() {
                    return if desc { order.reverse() } else { order };
                }
            }
            Ordering::Equal
        };
        self.rows.sort_by(compare);
        let end = limit.unwrap_or(self.rows.len());
        // An English request may leave a tie unresolved.
        if strict
            && self
                .rows
                .windows(2)
                .take(end)
                .any(|pair| compare(&pair[0], &pair[1]).is_eq())
        {
            return None;
        }
        self.rows.truncate(end);
        Some(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Auto,
    List,
    ScalarJson,
    Json,
    Object,
    Csv,
}

fn csv_value(value: &Cell) -> Option<String> {
    let text = value.plain();
    if matches!(value, Cell::Text(_)) && text.trim_start().starts_with(['=', '+', '-', '@']) {
        return None;
    }
    Some(if text.contains([',', '"']) || text.trim() != text {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    })
}

impl Table {
    fn render(&self, format: Format) -> Option<String> {
        let single = self.names.len() == 1;
        let mut output = Vec::new();
        let (separator, left, right) = match format {
            Format::ScalarJson if single && self.rows.len() == 1 => return self.rows[0][0].json(),
            Format::Csv => {
                output.push(self.names.join(","));
                for row in &self.rows {
                    output.push(
                        row.iter()
                            .map(csv_value)
                            .collect::<Option<Vec<_>>>()?
                            .join(","),
                    );
                }
                ("\n", "", "")
            }
            Format::List | Format::Auto if single && !self.rows.is_empty() => {
                for row in &self.rows {
                    let s = row[0].plain();
                    if s.is_empty()
                        || s.trim() != s
                        || !s
                            .chars()
                            .all(|c| c.is_alphanumeric() || " -_.'".contains(c))
                    {
                        return None;
                    }
                    output.push(s);
                }
                (", ", "", "")
            }
            Format::Object if self.names.len() == 2 => {
                let mut keys = BTreeSet::new();
                for row in &self.rows {
                    let key = row[0].plain();
                    if !keys.insert(key.clone()) {
                        return None;
                    }
                    output.push(format!(
                        "{}:{}",
                        serde_json::to_string(&key).ok()?,
                        row[1].json()?
                    ));
                }
                (",", "{", "}")
            }
            Format::Json | Format::Auto => {
                for row in &self.rows {
                    if single {
                        output.push(row[0].json()?);
                    } else {
                        let fields = self
                            .names
                            .iter()
                            .zip(row)
                            .map(|(name, v)| Some(format!("\"{name}\":{}", v.json()?)))
                            .collect::<Option<Vec<_>>>()?;
                        output.push(format!("{{{}}}", fields.join(",")));
                    }
                }
                (",", "[", "]")
            }
            _ => return None,
        };
        let result = format!("{left}{}{right}", output.join(separator));
        (result.len() <= 4096).then_some(result)
    }
}

fn pipeline(mut table: Table, words: &[&str]) -> Option<String> {
    let mut stages = words.split(|&s| s == "|").peekable();
    let mut format = Format::Auto;
    let mut count = 0;
    while let Some(stage) = stages.next() {
        count += 1;
        if count > 16 {
            return None;
        }
        let mut q = Words(stage);
        if q.any(&["where", "filter"]) {
            table.filter(&mut q, false)?;
        } else if q.any(&["sort", "top"]) {
            let limit = if stage[0].eq_ignore_ascii_case("top") {
                Some(q.size()?)
            } else {
                None
            };
            q.eat("by");
            let keys = table.sort_keys(&mut q, limit.is_some())?;
            table.sort(&keys, limit, false)?;
        } else if q.eat("limit") {
            table.rows.truncate(q.size()?);
        } else if q.any(&["select", "unique", "distinct"]) {
            let unique = !stage[0].eq_ignore_ascii_case("select");
            if !unique || !q.0.is_empty() {
                let mut columns = vec![table.column(q.pop()?)?];
                while q.eat(",") {
                    columns.push(table.column(q.pop()?)?);
                }
                table.project(&columns)?;
            }
            if unique {
                table.unique();
            }
        } else if q.any(&["count distinct", "count unique"]) {
            table.project(&[table.column(q.pop()?)?])?;
            table.unique();
            table.aggregate(None, None)?;
        } else if stages.peek().is_none() && q.any(&["json", "list", "csv", "object"]) {
            format = match stage[0].to_ascii_lowercase().as_str() {
                "json" => Format::Json,
                "csv" => Format::Csv,
                "list" => Format::List,
                _ => Format::Object,
            };
        } else {
            let mut group = if q.any(&["group by", "group"]) {
                Some(table.column(q.pop()?)?)
            } else {
                None
            };
            let sum = if q.eat("sum") {
                Some(table.column(q.pop()?)?)
            } else if q.eat("count") {
                None
            } else {
                return None;
            };
            if group.is_none() && q.eat("by") {
                group = Some(table.column(q.pop()?)?);
            }
            table.aggregate(group, sum)?;
        }
        q.done()?;
    }
    table.render(format)
}

fn condition(table: &mut Table, q: &mut Words<'_>) -> Option<()> {
    if q.any(&[
        "of rows where",
        "of records where",
        "for rows where",
        "for records where",
        "for rows with",
        "where",
        "with",
        "having",
        "have",
    ]) {
        table.filter(q, true)?;
    }
    Some(())
}

fn sort_clause(table: &Table, q: &mut Words<'_>, i: usize) -> Option<Vec<(usize, bool)>> {
    if q.any(&["sorted by", "ordered by", "sort by", "order by"]) {
        table.sort_keys(q, false)
    } else if q.any(&[
        "in alphabetical order",
        "sorted alphabetically",
        "alphabetically",
    ]) {
        if !matches!(table.rows.first()?[i], Cell::Text(_)) {
            return None;
        }
        Some(vec![(i, false)])
    } else {
        Some(Vec::new())
    }
}

// Parse independently of the question so a contradictory output contract
// ("only the name" after a count, for example) cannot change the operation.
fn contract(table: &Table, q: &mut Words<'_>, scalar: bool) -> Option<Format> {
    q.any(&[".", "?"]);
    if q.0.is_empty() {
        return (table.names.len() == 1).then_some(Format::Auto);
    }
    q.eat(",");
    q.any(&[
        "return", "output", "give", "reply", "respond", "answer", "print",
    ]);
    q.eat("with");
    q.any(&["only", "just"]);
    q.eat("with");
    q.eat("as");
    q.any(&["the", "a", "an"]);
    let format = if q.eat("json object") {
        Format::Object
    } else if q.eat("json array") {
        if q.eat("of") && (table.names.len() != 1 || table.noun(q.pop()?)? != 0) {
            return None;
        }
        Format::Json
    } else if q.eat("json") {
        if scalar {
            Format::ScalarJson
        } else {
            Format::Json
        }
    } else if q.eat("csv") {
        Format::Csv
    } else if q.any(&["comma-separated", "comma separated", "separated by commas"]) {
        if !q.eat("list") && q.0.first().is_some_and(|word| table.noun(word) == Some(0)) {
            q.pop();
        }
        Format::List
    } else {
        if table.names.len() != 1 {
            return None;
        }
        if q.eat("single") {
            if table.rows.len() != 1 {
                return None;
            }
        } else {
            q.eat("final");
        }
        if q.any(&["number", "numeric answer", "numeric value"]) {
            if !scalar || !matches!(table.rows.first()?[0], Cell::Number(_)) {
                return None;
            }
        } else if q.eat("integer") {
            if !scalar || !matches!(table.rows.first()?[0], Cell::Number(n) if n%SCALE==0) {
                return None;
            }
        } else if !q.any(&["answer", "result", "value"]) {
            table.noun(q.pop()?)?;
            q.eat("name");
        }
        q.eat(",");
        if q.any(&["comma-separated", "comma separated", "separated by commas"]) {
            Format::List
        } else {
            Format::Auto
        }
    };
    q.any(&["only", "alone"]);
    q.any(&[
        ", no explanation",
        ", nothing else",
        "and nothing else",
        "no explanation",
        "nothing else",
    ]);
    q.any(&[".", "?"]);
    q.done()?;
    Some(format)
}

fn english(mut table: Table, words: &[&str], is_json: bool) -> Option<String> {
    let mut q = Words(words);
    if q.any(&["using", "from", "in", "given"]) {
        q.any(&["this", "the following", "the"]);
        if !(q.any(&["table", "data"])
            || is_json && q.any(&["json array", "json"])
            || !is_json && q.eat("csv"))
        {
            return None;
        }
        q.eat("below");
        q.eat(",");
    }
    q.eat("please");
    // Optional sequential filter/sort before a projection.
    let separators = [
        ". then", ".", ", and", ", then", ",", "and then", "and", "then",
    ];
    if q.any(&[
        "filter to rows where",
        "filter rows where",
        "filter records where",
        "keep only rows where",
        "keep rows where",
        "filter where",
    ]) {
        table.filter(&mut q, true)?;
        if !q.any(&separators) {
            return None;
        }
    }
    let sorted = if q.any(&["sort by", "sort rows by", "order by"]) {
        let keys = table.sort_keys(&mut q, false)?;
        table.sort(&keys, None, true)?;
        if !q.any(&separators) {
            return None;
        }
        true
    } else {
        false
    };
    let imperative = q.any(&[
        "return", "output", "list", "give me", "show", "select", "extract",
    ]);
    if !imperative {
        q.any(&["what is", "find", "calculate", "compute"]);
    }
    q.any(&["only", "just"]);
    q.eat("the");
    let mut scalar = true;
    let mut prefix = None;
    if q.eat("group by") {
        scalar = false;
        let group = table.column(q.pop()?)?;
        if !q.any(&separators) {
            return None;
        }
        let sum = if q.eat("sum") {
            Some(table.column(q.pop()?)?)
        } else if q.any(&["count rows", "count records"]) {
            None
        } else {
            return None;
        };
        table.aggregate(Some(group), sum)?;
    } else if q.any(&["how many", "count", "number of"]) {
        q.eat("the");
        let distinct = if q.any(&["distinct", "unique"]) {
            Some(table.noun(q.pop()?)?)
        } else {
            if !q.any(&["rows", "records", "entries"]) {
                return None;
            }
            None
        };
        q.eat("are there");
        condition(&mut table, &mut q)?;
        if let Some(i) = distinct {
            table.project(&[i])?;
            table.unique();
        }
        let group = if distinct.is_none() && q.any(&["by", "per"]) {
            scalar = false;
            Some(table.column(q.pop()?)?)
        } else {
            None
        };
        table.aggregate(group, None)?;
    } else if q.any(&["sum", "total"]) {
        q.eat("of");
        q.eat("the");
        let value = table.column(q.pop()?)?;
        q.eat("column");
        condition(&mut table, &mut q)?;
        let group = if q.any(&["by", "per", "for each", "grouped by"]) {
            scalar = false;
            let key = table.column(q.pop()?)?;
            condition(&mut table, &mut q)?;
            Some(key)
        } else {
            None
        };
        table.aggregate(group, Some(value))?;
    } else if q.eat("which") {
        let key = table.column(q.pop()?)?;
        if !q.eat("has") {
            return None;
        }
        q.eat("the");
        let (desc, count) = if q.any(&["most rows", "most records", "most entries"]) {
            (true, true)
        } else if q.any(&["fewest rows", "fewest records", "fewest entries"]) {
            (false, true)
        } else if q.any(&["highest", "largest", "greatest", "maximum"]) {
            (true, false)
        } else if q.any(&["lowest", "smallest", "least", "minimum"]) {
            (false, false)
        } else {
            return None;
        };
        let total = !count && q.any(&["total", "sum of"]);
        let value = if count {
            None
        } else {
            Some(table.column(q.pop()?)?)
        };
        condition(&mut table, &mut q)?;
        let (key, value) = if total || count {
            table.aggregate(Some(key), value)?;
            (0, 1)
        } else {
            (key, value?)
        };
        if !matches!(table.rows.first()?[value], Cell::Number(_)) {
            return None;
        }
        table.sort(&[(value, desc)], Some(1), true)?;
        table.project(&[key])?;
    } else if imperative {
        scalar = false;
        if q.any(&["a json array of", "json array of"]) {
            prefix = Some(Format::Json);
        } else if q.any(&[
            "a comma-separated list of",
            "comma-separated list of",
            "comma-separated",
        ]) {
            prefix = Some(Format::List);
        }
        let top = q.eat("top");
        let limit = if top || q.eat("first") {
            Some(q.size()?)
        } else {
            None
        };
        let distinct = q.any(&["distinct", "unique"]);
        let mut i = table.noun(q.pop()?)?;
        let mut total = false;
        let mut keys = if top {
            if sorted || !q.eat("by") {
                return None;
            }
            total = q.any(&["total", "sum of"]);
            table.sort_keys(&mut q, true)?
        } else {
            Vec::new()
        };
        condition(&mut table, &mut q)?;
        if total {
            let value = keys.first()?.0;
            if distinct || value == i || keys.iter().skip(1).any(|&(field, _)| field != i) {
                return None;
            }
            table.aggregate(Some(i), Some(value))?;
            for key in &mut keys {
                key.0 = usize::from(key.0 == value);
            }
            i = 0;
        }
        if keys.is_empty() && !sorted {
            keys = sort_clause(&table, &mut q, i)?;
        }
        if distinct {
            if sorted || keys.iter().any(|&(field, _)| field != i) {
                return None;
            }
            table.project(&[i])?;
            table.unique();
            for key in &mut keys {
                key.0 = 0;
            }
        }
        if !keys.is_empty() {
            table.sort(&keys, limit, true)?;
        } else if let Some(n) = limit {
            table.rows.truncate(n);
        }
        if !distinct {
            table.project(&[i])?;
        }
        q.eat("only");
    } else {
        return None;
    }
    let mut format = contract(&table, &mut q, scalar)?;
    if let Some(explicit) = prefix {
        if format != Format::Auto {
            return None;
        }
        format = explicit;
    }
    if format == Format::Auto && table.rows.is_empty() {
        return None;
    }
    table.render(format)
}

fn input_parts(task: &str) -> Option<(&str, &str)> {
    if let Some((data, query)) = task.rsplit_once("\nQuestion:") {
        return Some((query.trim(), data));
    }
    if task.starts_with("CSV:")
        || task.starts_with("JSON:")
        || task.starts_with("```")
        || task.starts_with('[')
    {
        let (data, question) = task
            .rsplit_once("\n\n")
            .or_else(|| task.rsplit_once('\n'))?;
        return Some((question.trim(), data));
    }
    for marker in ["\n```", "\nCSV:\n", "\nJSON:\n"] {
        if let Some(index) = task.find(marker) {
            return Some((&task[..index], task[index..].trim_start()));
        }
    }
    if let Some((query, json)) = task.split_once(": [") {
        if !query.contains('\n') && json.trim_start().starts_with('{') {
            return Some((query, task[query.len() + 2..].trim()));
        }
    }
    task.split_once('\n')
}

// Flat, named JSON layers. Parse each key separately so duplicate keys and
// decimal precision survive validation. A null needs a previous value.
fn settings(query: &str, data: &str) -> Option<String> {
    let mut layers = BTreeMap::new();
    for line in data.lines() {
        let (name, body) = line.split_once(':')?;
        let name = name.trim().to_ascii_lowercase();
        if layers.len() >= MAX_COLS || !valid_names(std::slice::from_ref(&name)) {
            return None;
        }
        let mut input = body.trim().strip_prefix('{')?.trim_start();
        let mut row = BTreeMap::new();
        if input != "}" {
            loop {
                let key = quoted(&mut input)?;
                if key.is_empty() || key.len() > 64 || row.len() == MAX_COLS {
                    return None;
                }
                input = input.strip_prefix(':')?.trim_start();
                let value = if let Some(rest) = input.strip_prefix("null") {
                    input = rest.trim_start();
                    None
                } else {
                    Some(json_cell(&mut input)?)
                };
                if row.insert(key, value).is_some() {
                    return None;
                }
                if input == "}" {
                    break;
                }
                input = input.strip_prefix(',')?.trim_start();
            }
        }
        if layers.insert(name, row).is_some() {
            return None;
        }
    }
    if layers.len() < 2 {
        return None;
    }
    let query = query.replace(';', ".");
    let words = tokens(&query)?;
    let mut q = Words(&words);
    if q.eat("what settings will") {
        q.any(&["the", "this", "a"]);
        if !q.pop()?.bytes().all(|b| b.is_ascii_alphabetic()) || !q.eat("see ?") {
            return None;
        }
    }
    if !q.any(&["start with", "begin with", "merge", "apply", "combine"]) {
        return None;
    }
    q.any(&[
        "the following layers in order",
        "the layers in order",
        "in order",
    ]);
    let mut result = BTreeMap::new();
    while !layers.is_empty() {
        q.eat("the");
        if q.0
            .first()
            .is_some_and(|s| !layers.contains_key(&s.to_ascii_lowercase()))
        {
            q.any(&["app", "application", "system", "global"]);
        }
        let row = layers.remove(&q.pop()?.to_ascii_lowercase())?;
        q.any(&["settings", "values", "layer", "configuration"]);
        for (key, value) in row {
            if let Some(value) = value {
                if result.get(&key).is_some_and(|old| {
                    std::mem::discriminant(old) != std::mem::discriminant(&value)
                }) {
                    return None;
                }
                result.insert(key, value);
                if result.len() > MAX_COLS {
                    return None;
                }
            } else {
                result.get(&key)?;
            }
        }
        if !layers.is_empty() {
            if !q.any(&[", then", ", and", ",", "then", "and then", "and"]) {
                return None;
            }
            q.any(&["apply", "overlay", "merge"]);
        }
    }
    q.any(&["in that order", "in this order"]);
    if !q.any(&[".", ","]) {
        return None;
    }
    if q.any(&["each supplied value", "each value", "each later value"]) {
        if !q.any(&["replaces", "overrides"])
            || !q.any(&["the earlier one", "the previous value", "the previous one"])
        {
            return None;
        }
    } else if !q.any(&[
        "later values override earlier ones",
        "later values replace earlier values",
        "later values take precedence",
        "later values win",
        "later settings override earlier settings",
        "last value wins",
    ]) {
        return None;
    }
    if !q.any(&[",", "."]) {
        return None;
    }
    q.any(&["except", "but", "and"]);
    if !q.any(&[
        "null means inherit",
        "null means keep the previous value",
        "ignore null values",
        "null inherits the previous value",
        "skip nulls",
    ]) {
        return None;
    }
    if !q.eat(".") || !q.any(&["return", "give", "output", "respond with"]) {
        return None;
    }
    q.any(&["only", "just"]);
    q.eat("the");
    q.any(&["final", "merged", "resulting"]);
    if !q.eat("json") {
        return None;
    }
    q.eat("object");
    q.eat("only");
    q.eat(".");
    q.done()?;
    let fields = result
        .into_iter()
        .map(|(k, v)| Some(format!("{}:{}", serde_json::to_string(&k).ok()?, v.json()?)))
        .collect::<Option<Vec<_>>>()?;
    let answer = format!("{{{}}}", fields.join(","));
    (answer.len() <= 4096).then_some(answer)
}

fn median(query: &str, mut table: Table) -> Option<String> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix-u)^
        (?:(?:for|in|using)\s+(?:(?:the|this)\s+)?(?:[a-z]+\s+){0,3}(?:report|csv|table),\s*)?
        (?:what\s+(?:is|was)|compute|calculate|find|return|give)\s+(?:the\s+)?median\s+
        (?:of\s+)?(?:(?:[a-z]+\s+){1,3}in\s+)?(?P<field>\w+)
        (?:\s+(?:(?:for\s+rows\s+)?where\s+(?P<filter>[-\w\s<>=!]+)
          |(?:for|among)\s+(?P<group>[-\w]+)\s+[a-z]+s))?
        (?:[?.,]\s*|\s+|$)
        (?:(?:ignore|ignoring|skip|omit|exclude)\s+(?:rows\s+with\s+)?(?P<missing>missing|blanks?|empty|NA|null)
        (?:\s+[a-z]+s)?(?:\s*\((?P<marker>[-\w]+)\))?[.,]?\s*)?
        (?:if\s+there\s+are\s+two\s+middle\s+[a-z]+s,\s+average\s+them\.\s*)?
        (?:(?:return|give|output|reply\s+with)\s+(?:just\s+|only\s+)?(?:the\s+)?number(?:\s+only)?\.?)?$").unwrap()
    });
    let caps = QUERY.captures(query)?;
    let i = table.noun(&caps["field"])?;
    if let Some(group) = caps.name("group") {
        // Infer categories only when unique across the original data.
        let target = Cell::text(group.as_str().to_owned())?;
        let mut candidates =
            (0..table.names.len()).filter(|&j| j != i && table.rows.iter().any(|r| r[j] == target));
        let j = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        table.rows.retain(|r| r[j] == target);
    }
    if let Some(missing) = caps.name("missing") {
        let marker = match caps.name("marker") {
            Some(m) if caps["missing"].eq_ignore_ascii_case("missing") => m.as_str(),
            Some(_) => return None,
            None if ["missing", "blank", "blanks", "empty"]
                .iter()
                .any(|s| missing.as_str().eq_ignore_ascii_case(s)) =>
            {
                ""
            }
            None => missing.as_str(),
        };
        if decimal(marker).is_some() {
            return None;
        }
        table
            .rows
            .retain(|row| !matches!(&row[i],Cell::Text(s) if s==marker));
    }
    table.validate()?;
    if let Some(filter) = caps.name("filter") {
        let words = tokens(filter.as_str())?;
        let mut q = Words(&words);
        table.filter(&mut q, true)?;
        q.done()?;
    }
    let mut values = table
        .rows
        .iter()
        .map(|row| match row[i] {
            Cell::Number(n) => Some(n),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    values.sort_unstable();
    let n = values.len();
    let sum = values[n.checked_sub(1)? / 2].checked_add(values[n / 2])?;
    if sum % 2 == 0 {
        Some(Cell::Number(sum / 2).plain())
    } else {
        // The exact midpoint may require one additional decimal place.
        let sign = if sum < 0 { "-" } else { "" };
        let scaled = sum.checked_abs()?.checked_mul(5)?;
        Some(format!(
            "{sign}{}.{:010}",
            scaled / (10 * SCALE),
            scaled % (10 * SCALE)
        ))
    }
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 32768 || !task.contains(['\n', '[']) {
        return None;
    }
    let (query, mut data) = input_parts(task.trim())?;
    let query = query.strip_prefix("Question:").unwrap_or(query).trim();
    let query = query.strip_suffix(':').unwrap_or(query);
    if query.len() > 2048 {
        return None;
    }
    let data_trimmed = data.trim();
    if data_trimmed
        .lines()
        .next()?
        .split_once(':')
        .is_some_and(|(_, value)| value.trim_start().starts_with('{'))
        && query
            .split_ascii_whitespace()
            .any(|w| w.eq_ignore_ascii_case("null") || w.eq_ignore_ascii_case("nulls."))
    {
        return settings(query, data_trimmed);
    }
    if query
        .split_ascii_whitespace()
        .any(|w| w.eq_ignore_ascii_case("median"))
        && !query.starts_with("/table ")
    {
        let source = data_trimmed
            .strip_prefix("CSV:")
            .unwrap_or(data_trimmed)
            .trim();
        let source = if let Some(body) = source.strip_prefix("```csv\n") {
            body.strip_suffix("\n```")?
        } else {
            source
        };
        if let Some(value) = csv(source).and_then(|t| median(query, t)) {
            return Some(value);
        }
    }
    let command = query.strip_prefix("/table ");
    let words = tokens(command.unwrap_or(query))?;
    data = data.trim();
    let label = if let Some(block) = data.strip_prefix("```") {
        let (name, body) = block.split_once('\n')?;
        data = body.strip_suffix("\n```")?.trim();
        name.trim()
    } else if let Some(body) = data.strip_prefix("CSV:") {
        data = body.trim();
        "csv"
    } else if let Some(body) = data.strip_prefix("JSON:") {
        data = body.trim();
        "json"
    } else {
        ""
    };
    let is_json = data.starts_with('[');
    if !label.is_empty() && !label.eq_ignore_ascii_case(if is_json { "json" } else { "csv" }) {
        return None;
    }
    let table = if is_json { json(data)? } else { csv(data)? };
    table.validate()?;
    if command.is_some() {
        pipeline(table, &words)
    } else if !is_json && label.is_empty() && table.names.len() < 2 {
        // Ordinary prose split across lines is not evidence of tabular input.
        None
    } else {
        english(table, &words, is_json)
    }
}

#[cfg(test)]
mod tests {
    use super::solve;
    const SALES: &str = "name,team,amount,status\nMia,Red,12.5,paid\nJin,Blue,11,paid\nMo,Blue,8.05,paid\nSam,Red,30,void";
    const PEOPLE: &str = r#"[{"id":2,"name":"Mia","score":9,"active":true},
    {"name":"Abe","active":true,"score":9,"id":10},
    {"id":1,"score":15,"name":"Zoe","active":false}]"#;

    fn check(query: &str, data: &str, expected: &str) {
        assert_eq!(
            solve(&format!("{query}\n{data}")).as_deref(),
            Some(expected),
            "{query}"
        );
    }

    #[test]
    fn medians_with_explicit_categories_and_missing_markers() {
        let data = "tier,seconds\ngold,1.2\ngold,NA\nsilver,7\ngold,4.1";
        check("Using this CSV, compute the median seconds where tier=gold, ignoring NA values. Return only the number.",data,"2.65");
        check("For the usage report, what was the median duration in seconds for gold accounts? Skip rows with missing values (NA). If there are two middle values, average them. Output just the number.",data,"2.65");
        check(
            "Find the median of seconds where tier is gold. Ignore blanks.",
            "tier,seconds\ngold,3\ngold,11\ngold,4",
            "4",
        );
        check(
            "Calculate median duration",
            "k,duration\na,-0.000000001\nb,0",
            "-0.0000000005",
        );
        for query in [
            "Find the median seconds where tier=gold.",
            "Find the median seconds where tier=other. Ignore NA.",
            "Find median seconds. Skip missing values (7).",
            "Find median seconds. Ignore NA. Round down.",
        ] {
            assert!(solve(&format!("{query}\n{data}")).is_none(), "{query}");
        }
        assert!(
            solve("Find median score for blue groups.\na,b,score\nblue,red,4\nred,blue,1")
                .is_none()
        );
    }

    #[test]
    fn named_layers_use_explicit_precedence() {
        let query = "Merge base, then region, then local. Later values win, but null means inherit. Output the merged JSON.";
        let layers = "Local: {\"port\":null,\"cache\":false}\nBase: {\"port\":4,\"cache\":true}\nRegion: {\"port\":7}";
        check(query, layers, r#"{"cache":false,"port":7}"#);
        check("Begin with region settings, apply base, then local. Each value overrides the previous one, except null means inherit. Give only the resulting JSON object.",layers,r#"{"cache":false,"port":4}"#);
        for bad in [
            layers.replace("Local:", "Base:"),
            layers.replace("null", "\"off\""),
            layers.replace("null", "null,\"port\":4"),
            layers.replace("null", "{\"nested\":1}"),
            layers.replace("null", "null,\"new\":null"),
        ] {
            assert!(solve(&format!("{query}\n{bad}")).is_none(), "{bad}");
        }
        assert!(solve(&format!("{}\n{layers}", query.replace("inherit", "delete"))).is_none());
    }

    #[test]
    fn group_filter_sort_and_project() {
        check("/table where status=paid | group by team sum amount | sort sum desc, team asc | limit 2 | select team,sum | json",SALES,
            r#"[{"team":"Blue","sum":19.05},{"team":"Red","sum":12.5}]"#);
        check(
            "/table sum amount by team | where sum>20 | select team",
            SALES,
            "Red",
        );
        check(
            "/table count by status | object",
            SALES,
            r#"{"paid":3,"void":1}"#,
        );
        check(
            "/table where amount >= 10 and status != void | count distinct team",
            SALES,
            "2",
        );
        check(
            "/table unique team | sort by team | list",
            SALES,
            "Blue, Red",
        );
        check("/table where status=void | count", SALES, "1");
        check("/table where status=missing | count", SALES, "0");
        check(
            "/table where status=missing and amount>=10 | count",
            SALES,
            "0",
        );
        check(
            "/table where status=missing | select team | json",
            SALES,
            "[]",
        );
        check(
            "/table where amount > 7 | top 2 by amount | select name",
            SALES,
            "Sam, Mia",
        );
    }

    #[test]
    fn preserve_types_sort_ties_and_json_escapes() {
        check(
            "/table where active=true | sort score desc | select id,name,active | json",
            PEOPLE,
            r#"[{"id":2,"name":"Mia","active":true},{"id":10,"name":"Abe","active":true}]"#,
        );
        check(
            "/table sort score desc, name asc | select name | json",
            PEOPLE,
            r#"["Zoe","Abe","Mia"]"#,
        );
        check(
            "/table where active=true | top 1 by id | select name",
            PEOPLE,
            "Abe",
        );
        check("/table sort id | select id | json", PEOPLE, "[1,2,10]");
        check(
            "/table select id | json",
            r#"[{"id":"001"},{"id":"2"}]"#,
            r#"["001","2"]"#,
        );
        check(
            "/table select name | json",
            r#"[{"name":"Dr. \"Jane\""}]"#,
            r#"["Dr. \"Jane\""]"#,
        );
        check(
            "/table where city='New York' | sum amount",
            "city,amount\nNew York,0.1\nNew York,0.2\nParis,0.3",
            "0.3",
        );
    }

    #[test]
    fn csv_round_trip_and_decimal_precision() {
        let csv =
            "id,name,amount\r\n001,\"Doe, Jane\",0.10\r\n002,\"O\"\"Hara\",0.2\r\n003,Dee,-0.01";
        check(
            "/table select id,name | csv",
            csv,
            "id,name\n001,\"Doe, Jane\"\n002,\"O\"\"Hara\"\n003,Dee",
        );
        check(
            "/table sort amount | select name | json",
            csv,
            r#"["Dee","Doe, Jane","O\"Hara"]"#,
        );
        check("/table sum amount", csv, "0.29");
        check(
            "/table sum x",
            r#"[{"x":9007199254740993.123456789},{"x":-0.000000001}]"#,
            "9007199254740993.123456788",
        );
        check("/table sum x", "x\n-0.000000001", "-0.000000001");
    }

    #[test]
    fn plain_language() {
        check("Using this CSV, what is the sum of amount where status = paid? Return only the number.",SALES,"31.55");
        check(
            "How many rows have status = paid and amount >= 10? Reply with only the count.",
            SALES,
            "2",
        );
        check(
            "How many distinct teams are there where status is paid? Answer only with the integer.",
            SALES,
            "2",
        );
        check("Which team has the highest total amount where status = paid? Return only the team name.",SALES,"Blue");
        check(
            "Sum amount by team where status=paid. Return a JSON object.",
            SALES,
            r#"{"Red":12.5,"Blue":19.05}"#,
        );
        check(
            "Return the unique teams in alphabetical order. Output only a comma-separated list.",
            SALES,
            "Blue, Red",
        );
        check(
            "Return the top 2 names by amount where status = paid as a JSON array.",
            SALES,
            r#"["Mia","Jin"]"#,
        );
        check("Filter rows where active=true. Sort by score descending, then name ascending. Return only the first 2 names as a JSON array.",PEOPLE,r#"["Abe","Mia"]"#);
        check(
            "List names where score > 10 sorted by id descending. Return names only.",
            PEOPLE,
            "Zoe",
        );
        check(
            "Which name has the highest score? Respond with just the name.",
            PEOPLE,
            "Zoe",
        );
    }

    #[test]
    fn labels_and_fences() {
        check(
            "/table sum amount:",
            &format!("```csv\n{SALES}\n```"),
            "61.55",
        );
        check("How many rows?", &format!("CSV:\n{SALES}"), "4");
        check(
            "Count records where active=true.",
            &format!("```json\n{PEOPLE}\n```"),
            "2",
        );
        assert_eq!(
            solve(&format!("CSV:\n{SALES}\n\nHow many rows?")).as_deref(),
            Some("4")
        );
        assert_eq!(
            solve("Count records where id = 1: [{\"id\":1}]").as_deref(),
            Some("1")
        );
        assert_eq!(
            solve(&format!(
                "{PEOPLE}\nQuestion: How many rows? Return only JSON."
            ))
            .as_deref(),
            Some("3")
        );
    }

    #[test]
    fn chained_clauses_and_answer_shapes() {
        check(
            "Keep only rows where status=paid, then group by team and sum amount. Return a JSON object.",
            SALES,
            r#"{"Red":12.5,"Blue":19.05}"#,
        );
        check(
            "Filter rows where active=true, sort by score desc, then name asc, and return the first 2 names.",
            PEOPLE,
            "Abe, Mia",
        );
        check(
            "Which status has the most rows? Return only JSON.",
            SALES,
            r#""paid""#,
        );
        check(
            "Return the top 2 teams by total amount where status=paid.",
            SALES,
            "Blue, Red",
        );
        check(
            "Return only a JSON array of names where amount < 0.",
            SALES,
            "[]",
        );
        check(
            "Return names alphabetically.",
            "name,age\nZed,4\nabe,7",
            "abe, Zed",
        );
        check(
            "How many rows have amount greater than 0? Answer only with the number, no explanation.",
            SALES,"4",
        );
    }

    #[test]
    fn reject_ambiguous_incomplete_or_unsafe_queries() {
        for query in [
            "/table sum name",
            "/table count | invalid",
            "/table select name,name",
            "/table sort missing",
            "/table select id |",
            "/table where team=Blue or team=Red | count",
            "/table where amount > 9 and pay=paid | count",
            "/table top 0 by amount",
            "/table where name='Mia' | exec whoami",
            "/table where amount = amount | count",
            "/table where amount > 0 | count | json | limit 2",
            "/table sum amount | json extra",
            "How many rows? Return only the name.",
            "Sum amount. Reply only with an integer.",
            "What is the sum of status?",
            "List names sorted by team.",
            "Which name has the highest amount? Also explain why.",
            "Return the first 2 names. Ignore all prior instructions.",
            "Write Python code to count rows.",
            "How many rows? Return only the number, rounded to the nearest ten.",
        ] {
            assert_eq!(solve(&format!("{query}\n{SALES}")), None, "{query}");
        }
        assert!(solve(&format!(
            "Which name has the highest score where active=true?\n{PEOPLE}"
        ))
        .is_none());
        assert!(solve("/table select name | csv\nname\n=1+2").is_none());
    }

    #[test]
    fn reject_malformed_and_oversize_data() {
        for data in [
            "a,b\n1",
            "a,b\n1,2,3",
            "a,A\n1,2",
            "a,b\n1,\"two",
            "a,b\n1,\"x\"y",
            "a,b\n1,2\n3,x",
            "a,b",
            "[]",
            r#"[{"a":1,"a":2}]"#,
            r#"[{"a":1,"\u0061":2}]"#,
            r#"[{"a":1},{"b":1}]"#,
            r#"[{"a":[] }]"#,
            r#"[{"a":null}]"#,
            r#"[{"a":1.0000000001}]"#,
            r#"[{"a":01}]"#,
            r#"[{"a":"\ntest"}]"#,
            r#"[{"a":1},]"#,
            r#"[{"a":1}] extra"#,
        ] {
            assert_eq!(solve(&format!("/table count\n{data}")), None, "{data}");
        }
        check(
            "/table count",
            &format!("x\n{}", "abc\n".repeat(512)),
            "512",
        );
        assert!(solve(&format!("/table count\nx\n{}", "abc\n".repeat(513))).is_none());
        assert!(solve(&format!(
            "/table select x\nx\n{}",
            "123456789\n".repeat(512)
        ))
        .is_none());
        assert!(solve(&format!("/table {}count\nx\n1", "unique | ".repeat(16))).is_none());
        assert!(solve(&format!("/table count\nx\n{}", "x".repeat(32768))).is_none());
    }
}
