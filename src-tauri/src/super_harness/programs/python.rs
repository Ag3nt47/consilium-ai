use super::vm::{evaluate, Output};

// Monty lacks a few stdlib functions. Bind only the referenced subset inside
// the same guest. These helpers get no access to the host Python installation.
const HEAP: &str = r#"def heappushpop(heap, item):
    if not heap or not heap[0] < item:
        return item
    removed = heap[0]
    pos = 0
    while pos * 2 + 1 < len(heap):
        child = pos * 2 + 1
        if child + 1 < len(heap) and not heap[child] < heap[child+1]:
            child += 1
        heap[pos] = heap[child]
        pos = child
    while pos > 0:
        parent = (pos - 1) // 2
        if not item < heap[parent]:
            break
        heap[pos] = heap[parent]
        pos = parent
    heap[pos] = item
    return removed
"#;

const SUB: &str = r#"def __sb_sub(pattern, fn, text, count=0):
    parts = []
    start = 0
    for match in re.finditer(pattern, text):
        if count and len(parts) >= 2 * count:
            break
        parts.append(text[start:match.start()])
        parts.append(fn(match))
        start = match.end()
    parts.append(text[start:])
    return ''.join(parts)
"#;

fn compatible(code: &str) -> Option<String> {
    // Restrict rewrites to complete, single-line statements. No edits to
    // strings, debug interpolation, multiline literals or attribute chains.
    if code.contains("'''") || code.contains("\"\"\"") || code.contains("\\\n") {
        return None;
    }
    let mut source = String::new();
    if code.starts_with("from heapq import heappushpop\n") {
        source.push_str(HEAP);
        source.push_str(code.split_once('\n')?.1);
    } else if code.starts_with("import re\n") {
        let (body, expr) = code.rsplit_once('\n')?;
        let args = expr.strip_prefix("print(re.sub(")?.strip_suffix("))")?;
        let [func] =
            re!(r#"^r?(?:'[^']*'|\"[^\"]*\")\s*,\s*([A-Za-z_]\w*)\s*,\s*\w+(?:\s*,\s*\d+)?$"#)
                .captures(args)?
                .extract()
                .1;
        if !body.lines().any(|l| l.starts_with(&format!("def {func}("))) {
            return None;
        }
        source = format!("{body}\n{SUB}print(__sb_sub({args}))");
    } else {
        // A generator sharing an iterator with other consumers must stay
        // lazy. Identity projections with a scalar predicate need only filter.
        let generator = re!(
            r"^([a-zA-Z_]\w*)\s*=\s*\(\s*(\w+)\s+for\s+(\w+)\s+in\s+(\w+)\s+if\s+(\w+)\s*([<>!=]=?|==)\s*(-?\d+)\s*\)$"
        );
        let mut edited = false;
        for line in code.lines() {
            if let Some(c) = generator.captures(line) {
                let (_, [dest, output, item, iter, pred, op, value]) = c.extract();
                if output != item
                    || item != pred
                    || !code.lines().any(|l| {
                        l.split_once('=')
                            .is_some_and(|(a, b)| a.trim() == iter && b.trim().starts_with("iter("))
                    })
                    || code.contains("filter =")
                {
                    return None;
                }
                source += &format!("{dest} = filter(lambda {item}: {item} {op} {value}, {iter})");
                edited = true;
            } else {
                source += line;
            }
            source.push('\n');
        }
        if !edited {
            return None;
        }
    }
    Some(source)
}

pub(super) fn solve(header: &str, h: &str, code: &str) -> Option<String> {
    if h.contains("chunk") && h.contains("fill in") && h.contains("no short") {
        let c = re!(r"(?i)\b(?:exactly|length|size)\s+(\d+)\s+(?:bytes|items|elements|characters)")
            .captures(h)?;
        let size = c[1].parse::<i64>().ok()?;
        let target = re!(r"(?i)\bfill in\s+(\w+)\b").captures(header)?;
        let (_, [data,i,j,n,k,collection,offset,sign,step])=re!(r"(?x)^\w+\s*=\s*\[\s*(\w+)\[(\w+)\s*:\s*(\w+)\s*\+\s*(\d+)\]\s+for\s+(\w+)\s+in\s+range\(\s*0\s*,\s*len\((\w+)\)\s*([+-])\s*(\w+)\s*,\s*(\d+)\s*\)\s*\]$").captures(code)?.extract();
        if data != collection
            || i != j
            || i != k
            || sign != &target[1]
            || size != n.parse::<i64>().ok()?
            || size == 0
            || step.parse::<u64>().ok()? == 0
        {
            return None;
        }
        // Start + width <= len, and the stop argument of range is exclusive.
        return Some((if offset == "+" { 1 - size } else { size - 1 }).to_string());
    }
    if let Some(c)=re!(r"(?i)how many times does `?(\w+)`? (?:increase|increment) (?:when this runs|during execution)\?").captures(header){
        let name=&c[1];
        let mut updates=0;
        let mut init=0;
        for line in code.lines(){
            let compact=line.split_whitespace().collect::<String>();
            if compact==format!("{name}=0"){init+=1;}
            else if compact==format!("{name}+=1"){updates+=1;}
            else if compact.starts_with(name) && compact.contains('='){return None;}
        }
        if init!=1 || updates==0 || !h.contains("integer"){return None;}
        let value=evaluate(&format!("{code}\n{name}"),Output::Value)?;
        return Some(value.parse::<u64>().ok()?.to_string());
    }
    if !h.contains("print")
        || !code.contains("print(")
        || h.contains(" if ")
        || [
            "last line",
            "first line",
            "before ",
            "would ",
            "skip ",
            "without ",
        ]
        .iter()
        .any(|x| h.contains(x))
    {
        return None;
    }
    let value = evaluate(&compatible(code)?, Output::Printed)?;
    if value.trim() != value || value.contains('\n') || value.is_empty() {
        return None;
    }
    if h.contains("integers") {
        if !value.split(' ').all(|v| v.parse::<i128>().is_ok())
            || (h.contains("two integers") && value.split(' ').count() != 2)
        {
            return None;
        }
    } else if !h.contains("line") && !h.contains("output") {
        return None;
    }
    Some(value)
}
