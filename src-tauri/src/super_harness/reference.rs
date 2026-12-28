//! Retrieve one compact reference line for a recognized programming concept.
//! Static facts never supply a direct reply. A model still has to use the
//! fact with the code, names and output format in the current question.
type Card = (&'static [&'static str], &'static str);

// Every phrase group must match. Each group is a set of alternatives.
fn lookup(text: &str, cards: &[Card]) -> Option<&'static str> {
    cards
        .iter()
        .find(|(groups, _)| {
            groups
                .iter()
                .all(|g| g.split('|').any(|term| text.contains(term)))
        })
        .map(|c| c.1)
}

const PYTHON: &[Card] = &[
    (
        &["default", "mutable|list|dict|calls"],
        "Defaults persist across calls. Use None and initialize inside the function.",
    ),
    (
        &["dict|dictionary|mapping", "missing|exception|raise|absent"],
        "d[key] raises KeyError if absent. d.get(key) defaults to None.",
    ),
    (
        &["index|list", "exception|raise|out of range"],
        "Invalid sequence indices raise IndexError. Negative indices count from the end.",
    ),
    (
        &["iterat|loop", "delet|remov|mutat", "dict|keys"],
        "Iterate over list(d) to snapshot keys before changing the dictionary.",
    ),
    (
        &[".sort(|built-in", "sort|sorted"],
        "sorted(xs) returns a new list. xs.sort() mutates and returns None.",
    ),
    (
        &[".append(", "returns|return value|none|assign"],
        "list.append(x) mutates the list and returns None.",
    ),
    (
        &["remove|delete", "index|position"],
        "pop(i) removes by index and returns the item. remove(x) searches by value.",
    ),
    (
        &["tuple", "single|one-element|one element|comma"],
        "A single-item tuple needs a trailing comma, as in (item,).",
    ),
    (
        &["range(", "inclusive|include|through|off-by-one"],
        "range(start, stop) excludes stop. Include an upper bound by adding one.",
    ),
    (
        &["enumerate|indexes|indices", "loop|iterate|iteration"],
        "enumerate(xs) yields (index, value) pairs starting at zero.",
    ),
    (
        &["slice|slicing", "step|stop|negative|reverse"],
        "Slices exclude stop. A negative step walks toward smaller indices.",
    ),
    (
        &["iterator|generator", "next(|consume|exhaust"],
        "Each next consumes one element. sum sees only the remaining elements.",
    ),
    (
        &["copy|alias", "nested|shallow|deepcopy"],
        "A shallow copy shares nested objects. deepcopy copies them recursively.",
    ),
    (
        &["filenotfounderror|no such file", "open(|path"],
        "Relative paths resolve from the current working directory.",
    ),
    (
        &["async", "await|coroutine"],
        "Calling async def creates a coroutine. Await or schedule it to run.",
    ),
    (
        &["closure|lambda", "loop|capture"],
        "Loop closures look up the variable later. Bind a per-iteration default.",
    ),
    (
        &["except", "finally|else:"],
        "An else suite runs after success. Finally runs even on return.",
    ),
    (
        &[".join(|join strings", "str|list|separator"],
        "sep.join(strings) places the separator between adjacent strings.",
    ),
];
const WEB: &[Card] = &[
    (
        &[
            "strict|coerc|numeric string|equal type",
            "comparison|operator|==",
        ],
        "=== compares without coercion. !== is strict inequality.",
    ),
    (
        &[
            "null|undefined",
            "default|fallback",
            "zero|0|empty string|false|falsy",
        ],
        "The ?? operator defaults only for null or undefined, preserving 0 and false.",
    ),
    (
        &["optional chaining|safe access", "null|undefined"],
        "obj?.key short-circuits on null or undefined.",
    ),
    (
        &["=>|arrow", "object|literal", "return|undefined"],
        "An arrow returning an object implicitly needs parentheses, as in v => ({v}).",
    ),
    (
        &["settimeout", "promise|microtask|queuemicrotask|async"],
        "Run synchronous code first, then queued microtasks, then timer callbacks.",
    ),
    (
        &["promise.all", "reject|failure|error"],
        "Promise.all rejects on the first rejection. allSettled waits for every outcome.",
    ),
    (
        &[".sort(|sorting", "numeric|numbers|integers"],
        "JS sort defaults to string order. Use (a,b) => a-b for ascending numbers.",
    ),
    (
        &["spread|...", "copy|clone|shallow|nested"],
        "Spread copies one level. Later properties overwrite earlier ones.",
    ),
    (
        &[".splice(", "array|mutat|return"],
        "splice changes the array and returns removed items. slice copies a range.",
    ),
    (
        &["const ", "mutat|reassign|read-only"],
        "const protects the binding. Object properties can still change.",
    ),
    (
        &["nan", "check|test|equal"],
        "NaN is unequal to itself. Number.isNaN avoids type coercion.",
    ),
    (
        &["closure|loop", "var |let "],
        "var shares a function scope. A for loop using let gets per-iteration bindings.",
    ),
];
const SQL: &[Card] = &[
    (
        &["null", "first|fallback|default"],
        "COALESCE(a,b,...) returns the first non-NULL argument.",
    ),
    (
        &["null|missing", "where|predicate|compare"],
        "Use IS NULL for missing values and IS NOT NULL for present ones.",
    ),
    (
        &["count(", "null|distinct"],
        "COUNT(*) counts rows. COUNT(column) skips NULL. DISTINCT removes duplicates.",
    ),
    (
        &["left join", "row|count|missing"],
        "Each left row produces one row per match, or one row if unmatched.",
    ),
    (
        &["group by|aggregate", "filter|having|where"],
        "WHERE filters input rows. HAVING filters groups after aggregation.",
    ),
    (
        &["unique|deduplicate|duplicate", "select|query|rows"],
        "SELECT DISTINCT applies to the entire selected column combination.",
    ),
    (
        &["like ", "pattern|%|match"],
        "LIKE uses _ for exactly one character and % for zero or more characters.",
    ),
    (
        &["order by", "tie|limit|first"],
        "Use a unique tie-breaker for deterministic ORDER BY with LIMIT.",
    ),
    (
        &["rank(", "row_number|dense_rank"],
        "RANK leaves gaps after ties. DENSE_RANK skips gaps. ROW_NUMBER counts rows.",
    ),
];
const CS: &[Card] = &[
    (
        &[
            "array|index|buffer",
            "length|size",
            "past the end|bounds|off-by-one",
        ],
        "For length n, valid zero-based indices satisfy 0 <= i < n.",
    ),
    (
        &["row-major", "offset|index"],
        "Zero-based row-major offset = row * column_count + column.",
    ),
    (
        &["circular|ring buffer", "wrap|index|slot|capacity"],
        "Advance a ring index by k with (index + k) % capacity.",
    ),
    (
        &["binary search|halves", "complexity|big o|time bound"],
        "Halving the remaining interval gives logarithmic time, O(log n).",
    ),
    (
        &["equal keys|equal elements|equal values", "order|sort"],
        "Stable sorting keeps the original relative order of ties.",
    ),
    (
        &["unweighted|equal cost", "shortest|fewest", "graph|path"],
        "Breadth-first search finds shortest paths with unit edge costs.",
    ),
    (
        &[
            "nonnegative|non-negative",
            "shortest|minimum",
            "weighted|edge",
        ],
        "Dijkstra's algorithm finds shortest paths with nonnegative edge costs.",
    ),
    (
        &[
            "graph|dependency",
            "order|dependencies",
            "acyclic|dag|prerequisite",
        ],
        "A topological sort places every prerequisite before its dependents.",
    ),
    (
        &[
            "root|logarithmic",
            "smallest|minimum",
            "heap|data structure",
        ],
        "A min-heap keeps the smallest key at the root.",
    ),
    (
        &["root|logarithmic", "largest|maximum", "heap|data structure"],
        "A max-heap keeps the largest key at the root.",
    ),
    (
        &[
            "fifo|first-in, first-out|first in first out",
            "queue|data structure",
        ],
        "A FIFO queue removes the oldest item first.",
    ),
    (
        &[
            "lifo|last-in, first-out|last in first out",
            "stack|data structure",
        ],
        "A LIFO stack pops the most recently pushed item first.",
    ),
    (
        &["hash table|hash map|hashmap", "average|worst|complexity"],
        "Hash lookup averages O(1) with good dispersion. Worst case can be O(n).",
    ),
    (
        &["thread|concurren", "increment|shared counter"],
        "Read-modify-write can lose updates when threads read the same old value.",
    ),
    (
        &["tree", "inorder|in-order"],
        "Inorder visits the left subtree, node and right subtree.",
    ),
    (
        &["tree", "preorder|pre-order"],
        "Preorder visits the node, left subtree and right subtree.",
    ),
    (
        &["tree", "postorder|post-order"],
        "Postorder visits the left subtree, right subtree and node.",
    ),
    (
        &["http", "status|response", "success|created|no content"],
        "Common success codes include 200 OK, 201 Created and 204 No Content.",
    ),
    (
        &[
            "http",
            "status|response",
            "error|not found|denied|forbidden|unauthorized",
        ],
        "400 Bad Request, 401 Unauthorized, 403 Forbidden, 404 Not Found, 500 Server Error.",
    ),
];

pub(super) fn solve(t: &str) -> Option<String> {
    let any = |patterns: &[&str]| patterns.iter().any(|p| t.contains(p));
    let domain = if any(&["python", "def ", ".py:"]) {
        lookup(t, PYTHON)
    } else if any(&["javascript", "typescript", " js ", "console.log(", "=>"]) {
        lookup(t, WEB)
    } else if any(&["sql", "select ", "where ", "group by "]) {
        lookup(t, SQL)
    } else if t.contains("java ") && t.contains("string") && any(&["compare", "equals", "=="]) {
        Some("Java String.equals compares contents. == compares object identity.")
    } else if any(&["in c,", " c function", "c++", "int "])
        && t.contains("division")
        && any(&["double", "float", "fractional"])
    {
        Some("Cast an operand before division to preserve the fractional part.")
    } else {
        None
    };
    let line = domain.or_else(|| lookup(t, CS))?;
    Some(line.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_only_relevant_domains() {
        for (query, term) in [
            ("how to remove an item by index in python?", "pop(i)"),
            (
                "javascript should keep false and only use a default for null",
                "??",
            ),
            ("explain what sql count(x) does with null", "skips NULL"),
            ("which data structure gives fifo behavior?", "queue"),
            ("java string compare by value", "equals"),
            ("what is the time complexity of binary search?", "O(log n)"),
        ] {
            assert!(solve(query).unwrap().contains(term), "{query}");
        }
        for query in [
            "i want a new default list",
            "explain a snake called python",
            "sort names",
            "where are my keys?",
            "review this agenda",
        ] {
            assert!(solve(query).is_none());
        }
    }
    #[test]
    fn all_cards_are_short() {
        for (_, line) in PYTHON.iter().chain(WEB).chain(SQL).chain(CS) {
            assert!(line.len() <= 96, "{line}");
        }
    }
}
