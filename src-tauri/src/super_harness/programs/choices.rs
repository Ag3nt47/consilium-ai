//! Check proposed replacements against the stated behavior. Each candidate
//! executes in fresh guest memory. A trap or an inconclusive result is not a
//! vote for another candidate. No generated program is executed on the host.
use super::*;
use vm::{evaluate, Output};

pub(super) fn select(lang: &str, header: &str, code: &str) -> Option<String> {
    let h = header.to_ascii_lowercase();
    let matcher = re!(r"(?m)^([A-Z])[.)]\s+([^\r\n]+)$");
    let first = matcher.find(code)?.start();
    let template = code[..first].trim_end();
    let suffix = &code[first..];
    let mut seen = BTreeSet::new();
    let mut valid = Vec::new();
    let mut cursor = 0;
    for c in matcher.captures_iter(suffix) {
        let span = c.get(0)?;
        let label = c.get(1)?.as_str();
        let option = c.get(2)?.as_str().trim();
        if !suffix[cursor..span.start()].trim().is_empty()
            || !seen.insert(label)
            || seen.len() > 8
            || option.is_empty()
            || option.len() > 240
            || option.contains("___")
            || option.contains(';')
        {
            return None;
        }
        cursor = span.end();
        let good = match lang {
            "python" => python(&h, template, option)?,
            "javascript" => js(&h, template, option)?,
            "sqlite" => anti_join(&h, template, option)?,
            _ => return None,
        };
        if good {
            valid.push(label);
        }
    }
    if !suffix[cursor..].trim().is_empty() || seen.len() < 2 || valid.is_empty() {
        return None;
    }
    if h.contains("json array") && h.contains("letters") {
        if h.contains("alphabetical") {
            valid.sort_unstable();
        }
        return serde_json::to_string(&valid).ok();
    }
    if valid.len() != 1 || h.contains("json") {
        return None;
    }
    Some(valid[0].into())
}

fn split_pair(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b',' if depth == 0 => return Some((&text[..i], text[i + 1..].trim())),
            _ => (),
        }
    }
    None
}

fn check_python(src: String) -> Option<bool> {
    match evaluate(&src, Output::Literal)?.as_str() {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    }
}

fn python(h: &str, code: &str, opt: &str) -> Option<bool> {
    if h.contains("merge")
        && h.contains("overlapping")
        && h.contains("sorted")
        && h.contains("integer")
        && code.matches("___").count() == 2
    {
        let adjacent = h.contains("adjacent") && !h.contains("not adjacent");
        let [target] = re!(r"(?m)^(\w+)\s*=\s*\[\s*\]\s*$")
            .captures(code)?
            .extract()
            .1;
        let [input] = re!(r"(?m)^for\s+\w+\s*,\s*\w+\s+in\s+(\w+):")
            .captures(code)?
            .extract()
            .1;
        let (a, b) = split_pair(opt)?;
        let body = code.replacen("___", a, 1).replacen("___", b, 1);
        let mut program = format!("def __sb_merge({input}):\n");
        for line in body.lines() {
            program += &format!("    {line}\n");
        }
        program += &format!("    return {target}\n");
        // Compare on nested, adjacent, equal, crossing and separated endpoints.
        let spans = [
            (-6, -2),
            (-4, -3),
            (-1, 1),
            (0, 4),
            (6, 7),
            (7, 9),
            (12, 12),
            (12, 12),
        ];
        let mut merged: Vec<[i32; 2]> = Vec::new();
        for (left, right) in spans {
            if let Some(end) = merged
                .last_mut()
                .filter(|r| left <= r[1] + i32::from(adjacent))
            {
                end[1] = end[1].max(right);
            } else {
                merged.push([left, right]);
            }
        }
        return check_python(format!(
            "{program}__sb_merge({spans:?}) == {merged:?} and __sb_merge([]) == []"
        ));
    }
    if code.matches("___").count() != 1 {
        return None;
    }
    let patch = code.replace("___", opt);
    if h.contains("list")
        && (h.contains("independent") || h.contains("leave the other") || h.contains("separate"))
        && h.contains("empty")
    {
        let [name] = re!(r"^def\s+(\w+)\(\w+\):\s+return\s+___$")
            .captures(code)?
            .extract()
            .1;
        return check_python(format!(
            r#"{patch}
def __sb_unique(n):
    parts={name}(n)
    if parts != [[] for i in range(n)]:
        return False
    for i in range(n):
        parts[i].append(i)
    return parts == [[i] for i in range(n)]
__sb_unique(1) and __sb_unique(3) and __sb_unique(6)"#
        ));
    }
    if h.contains("comment")
        && h.contains("blank key")
        && h.contains("missing")
        && h.contains("preserve")
    {
        let marker = re!(r#"['"]?([#;%!])['"]? comments"#)
            .captures(h)?
            .get(1)?
            .as_str();
        let sep = re!(r#"\.partition\(['"]([^\w\s'"]+)['"]\)"#)
            .captures(code)?
            .get(1)?
            .as_str();
        let target = &re!(r"(?m)^(\w+)\s*=\s*\{\}").captures(code)?[1];
        let input = &re!(r"(?m)^for\s+\w+\s+in\s+(\w+):").captures(code)?[1];
        let data = format!(
            "['  {marker}no{sep}val', 'bare', '   {sep}test', ' x {sep}y{sep}z', 'q{sep}']"
        );
        return check_python(format!(
            "{input} = {data}\n{patch}\n{target} == {{'x':'y{sep}z','q':''}}"
        ));
    }
    if h.contains("callback") && h.contains("index") {
        let [name] = re!(r"(?m)^\s*(\w+)\.append\(___\)")
            .captures(code)?
            .extract()
            .1;
        let mut tests = Vec::new();
        for item in
            re!(r"(\w+)\[(\d+)\]\((-?\d+)\)\s+(?:must |should )?return\s+(-?\d+)").captures_iter(h)
        {
            if !name.eq_ignore_ascii_case(&item[1]) {
                return None;
            }
            tests.push(format!(
                "{}[{}]({})=={}",
                name, &item[2], &item[3], &item[4]
            ));
        }
        let scale = if h.contains("double") {
            2
        } else if h.contains("triple") {
            3
        } else {
            return None;
        };
        if !h.contains("add") {
            return None;
        }
        tests.push(format!(
            "all({name}[j](x)=={scale}*x+j for j in range(len({name})) for x in [-1,3])"
        ));
        return check_python(format!("{patch}\n{}", tests.join(" and ")));
    }
    None
}

fn js(h: &str, code: &str, opt: &str) -> Option<bool> {
    if code.matches("___").count() != 1 {
        return None;
    }
    let patch = code.replace("___", opt);
    let src = if h.contains("copies") && h.contains("object") && h.contains("preserv") {
        let [attr] = re!(r"\bits (\w+) (?:nested )?object")
            .captures(h)?
            .extract()
            .1;
        let [original] = re!(r"(?m)^(?:let|var|const)\s+(\w+)\s*=\s*\{")
            .captures(code)?
            .extract()
            .1;
        let c = re!(r"(?m)^(?:let|var|const)\s+(\w+)\s*=\s*___;?").captures(code)?;
        let dst = &c[1];
        let before = &code[..c.get(0)?.start()];
        // Compare all fields before any later mutation and verify identity
        // separately. Add a sentinel field to catch partial reconstructions.
        format!(
            r#"{before}
{original}.{attr}.__sbExtra=1;
const {dst}={opt};
{dst}!=={original} && {dst}.{attr}!=={original}.{attr}
 && JSON.stringify({dst})===JSON.stringify({original})"#
        )
    } else if h.contains("comparator") && h.contains("tie") && code.contains(".sort(") {
        let criteria = re!(r"\b(higher|lower|larger|smaller|longer|shorter)\s+(\w+)\s+first")
            .captures_iter(h)
            .collect::<Vec<_>>();
        let [one, two] = criteria.as_slice() else {
            return None;
        };
        let field = |key: &str| -> Option<String> {
            let words = opt.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            words
                .into_iter()
                .find(|w| *w == key || key.strip_suffix('s') == Some(*w))
                .map(str::to_string)
        };
        let (k1, k2) = (field(&one[2])?, field(&two[2])?);
        let sign = |d: &str| {
            if matches!(d, "higher" | "larger" | "longer") {
                -1
            } else {
                1
            }
        };
        let (d1, d2) = (sign(&one[1]), sign(&two[1]));
        let comparator = patch
            .split_once(".sort(")?
            .1
            .trim_end_matches(';')
            .strip_suffix(')')?;
        format!(
            r#"const __sbCompare=({comparator});
let __sbOK=true;
for(let a of [-2,0,3])for(let b of [-7,0,1]){{
 let x={{{k1}:a,{k2}:b}},y={{{k1}:0,{k2}:0}};
 let s=Math.sign({d1}*a||{d2}*b);
 if(Math.sign(__sbCompare(x,y))!==s || Math.sign(__sbCompare(y,x))!==-s) __sbOK=false;
}}
__sbOK"#
        )
    } else if h.contains("parallel")
        && h.contains("promise")
        && h.contains("input order")
        && h.contains("all succeed")
    {
        let [batch] = re!(r"async\s+function\s+(\w+)\(\w+\)")
            .captures(code)?
            .extract()
            .1;
        let [called] = re!(r"\b(\w+) returns a promise").captures(h)?.extract().1;
        // Settle in reverse order and require every invocation to have
        // started before the first settles.
        let src = format!(
            r#"const __sbJobs=[];
function {called}(x){{return new Promise(resolve=>__sbJobs.push(()=>resolve(x)))}}
{patch}
const __sbResult={batch}([9,2,5]);
const __sbParallel=__sbJobs.length===3;
__sbResult.then(values=>console.log(__sbParallel && JSON.stringify(values)==='[9,2,5]'));
__sbJobs.reverse().forEach(f=>f())"#
        );
        return as_bool(vm::javascript(&src, 1)?);
    } else {
        return None;
    };
    as_bool(vm::javascript(&src, 0)?)
}

fn as_bool(value: String) -> Option<bool> {
    match value.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn anti_join(h: &str, code: &str, opt: &str) -> Option<bool> {
    if !h.contains("anti-join") || !h.contains("non-null") {
        return None;
    }
    let [flag] = re!(r"\bno\s+(\w+)\s+\w+").captures(h)?.extract().1;
    let [column, yes, no] = re!(r"\b(\w+) is ([01]) for \w+ or ([01]) for \w+")
        .captures(h)?
        .extract()
        .1;
    if column != flag || yes == no {
        return None;
    }
    let [a,id,parents,alias,children,b,x,fk,y,key]=re!(r"(?i)^select\s+(\w+)\.(\w+)\s+from\s+(\w+)\s+(\w+)\s+left\s+join\s+(\w+)\s+(\w+)\s+on\s+(\w+)\.(\w+)\s*=\s*(\w+)\.(\w+)\s+___;?$").captures(code)?.extract().1;
    if a != alias || a != y || b != x || id != key {
        return None;
    }
    // Parent keys with no child, only nonmatches, both kinds, and only matches.
    let query=format!("WITH {parents}({id}) AS (VALUES(1),(2),(3),(4)), {children}({id},{fk},{column}) AS (VALUES (7,2,{no}),(8,3,{no}),(9,3,{yes}),(10,4,{yes})) {} ORDER BY 1",code.trim_end_matches(';').replace("___",opt));
    Some(vm::sqlite(&query)? == "[1,2]")
}
