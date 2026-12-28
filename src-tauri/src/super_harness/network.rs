//! Exact shortest paths and project schedules on small explicit graphs.
//! Keep identifiers case-sensitive even when recognizing prose.
use regex::Regex;
use std::sync::LazyLock;

const NODES: usize = 64;
const EDGES: usize = 128;

#[derive(Default)]
struct Graph<'a> {
    names: Vec<&'a str>,
    edges: Vec<(usize, usize, u64)>,
}

#[derive(Clone, Copy)]
struct Path {
    cost: u64,
    previous: Option<usize>,
    unique: bool,
}

impl Path {
    fn start(cost: u64) -> Self {
        Self {
            cost,
            previous: None,
            unique: true,
        }
    }

    // Ties propagate downstream. A unique last hop alone doesn't imply
    // that the entire route is unique.
    fn extend(self, from: usize, weight: u64) -> Option<Self> {
        Some(Self {
            cost: self.cost.checked_add(weight)?,
            previous: Some(from),
            unique: self.unique,
        })
    }
}

impl<'a> Graph<'a> {
    fn lookup(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|&n| n == name)
    }

    fn node(&mut self, name: &'a str) -> Option<usize> {
        if let Some(i) = self.lookup(name) {
            return Some(i);
        }
        if self.names.len() >= NODES {
            return None;
        }
        self.names.push(name);
        Some(self.names.len() - 1)
    }

    fn link(&mut self, from: usize, to: usize, weight: u64) -> Option<()> {
        if from == to
            || self.edges.len() >= EDGES
            || self.edges.iter().any(|&(a, b, _)| (a, b) == (from, to))
        {
            return None;
        }
        self.edges.push((from, to, weight));
        Some(())
    }

    fn answer(&self, paths: &[Option<Path>], mut end: usize, format: Format) -> Option<String> {
        let Format::Route(sep) = format else {
            return Some(paths[end]?.cost.to_string());
        };
        if !paths[end]?.unique {
            return None;
        }
        let mut route = vec![self.names[end]];
        while let Some(prev) = paths[end]?.previous {
            route.push(self.names[prev]);
            end = prev;
        }
        route.reverse();
        Some(route.join(sep))
    }

    // Dijkstra. With positive weights all optimal predecessors have
    // already been visited on settlement. Zero weights are fine for cost.
    fn shortest(&self, start: &str, end: &str, format: Format) -> Option<String> {
        let (source, target) = (self.lookup(start)?, self.lookup(end)?);
        if matches!(format, Format::Route(_)) && self.edges.iter().any(|e| e.2 == 0) {
            return None;
        }
        let mut done = vec![false; self.names.len()];
        let mut paths = vec![None; self.names.len()];
        paths[source] = Some(Path::start(0));
        loop {
            let (i, path) = paths
                .iter()
                .enumerate()
                .filter(|(i, _)| !done[*i])
                .filter_map(|(i, p)| Some((i, (*p)?)))
                .min_by_key(|(_, p)| p.cost)?;
            if i == target {
                return self.answer(&paths, target, format);
            }
            done[i] = true;
            for &(from, to, weight) in &self.edges {
                if from != i || done[to] {
                    continue;
                }
                let next = path.extend(i, weight)?;
                match &mut paths[to] {
                    Some(old) if old.cost < next.cost => (),
                    Some(old) if old.cost == next.cost => old.unique = false,
                    slot => *slot = Some(next),
                }
            }
        }
    }

    // Topological longest path. Every task starts as soon as its last
    // prerequisite finishes. Validate the entire graph, even for a single
    // task query, so a cycle elsewhere invalidates the project.
    fn schedule(
        &self,
        durations: &[u64],
        target: Option<(&str, bool)>,
        format: Format,
    ) -> Option<String> {
        let mut pending = vec![0; durations.len()];
        let mut paths = vec![None; durations.len()];
        for &(_, to, _) in &self.edges {
            pending[to] += 1;
        }
        let mut ready: Vec<_> = (0..durations.len()).filter(|&i| pending[i] == 0).collect();
        for &i in &ready {
            paths[i] = Some(Path::start(durations[i]));
        }
        while let Some(i) = ready.pop() {
            let path = paths[i]?;
            for &(from, to, _) in &self.edges {
                if from != i {
                    continue;
                }
                let next = path.extend(i, durations[to])?;
                match &mut paths[to] {
                    Some(old) if old.cost > next.cost => (),
                    Some(old) if old.cost == next.cost => old.unique = false,
                    slot => *slot = Some(next),
                }
                pending[to] -= 1;
                if pending[to] == 0 {
                    ready.push(to);
                }
            }
        }
        if pending.iter().any(|&n| n != 0) {
            return None;
        }
        if let Some((name, start)) = target {
            let i = self.lookup(name)?;
            let finish = paths[i]?.cost;
            let time = if start {
                finish.checked_sub(durations[i])?
            } else {
                finish
            };
            return Some(time.to_string());
        }
        let longest = paths.iter().flatten().map(|p| p.cost).max()?;
        let mut ends = (0..paths.len()).filter(|&i| paths[i].is_some_and(|p| p.cost == longest));
        let end = ends.next()?;
        if matches!(format, Format::Route(_)) && ends.next().is_some() {
            return None;
        }
        self.answer(&paths, end, format)
    }
}

#[derive(Clone, Copy)]
enum Format {
    Number,
    Route(&'static str),
}

fn format_request(text: &str) -> (&str, Option<Format>) {
    static OUTPUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^(?:(?:return|answer|reply|respond|give|print|output|write)(?: only)?(?: with)? )?",
        r"(?:(?:only|just) )?(?:the |an? )?(?:final |numeric |total |single |shortest )?",
        r"(?:(number|integer|value|distance|cost|length|weight|time|duration|answer)",
        r"|(?:path|route|nodes|vertices|tasks|critical path)(?: (?:as a |as |with )?",
        r"(comma[- ]separated(?: list)?|separated by commas|space[- ]separated|separated by spaces|separated by ->|using ->))?)",
        r"(?: only| alone)?(?:,? (?:no (?:units|explanation|other text)|without units))?$"
    )).unwrap()
    });
    if let Some((head, tail)) = text.rsplit_once(['.', '?', ';']) {
        if let Some(c) = OUTPUT.captures(tail.trim()) {
            let format = if let Some(value) = c.get(1) {
                if value.as_str().eq_ignore_ascii_case("answer") {
                    return (head.trim_end(), None);
                }
                Format::Number
            } else {
                Format::Route(match c.get(2).map(|s| s.as_str().to_ascii_lowercase()) {
                    Some(s) if s.contains("comma") => ", ",
                    Some(s) if s.contains("space") => " ",
                    _ => " -> ",
                })
            };
            return (head.trim_end(), Some(format));
        }
    }
    (text, None)
}

fn answer_format(path: bool, format: Option<Format>) -> Option<Format> {
    match (path, format) {
        (false, Some(Format::Route(_))) => None,
        (true, None) => Some(Format::Route(" -> ")),
        (_, requested) => Some(requested.unwrap_or(Format::Number)),
    }
}

// Read exactly one item separator, including an optional Oxford comma.
fn next_item(text: &str) -> Option<&str> {
    let s = text.trim_start();
    let rest = if let Some(t) = s.strip_prefix([',', ';']).or_else(|| s.strip_prefix(". ")) {
        let t = t.trim_start();
        t.strip_prefix("and ").unwrap_or(t)
    } else {
        text.strip_prefix(" and ")?
    };
    (!rest.is_empty()).then_some(rest)
}

fn read_edges<'a>(input: &'a str, expected_unit: Option<&str>) -> Option<Graph<'a>> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^(?:(?:in|given|consider|for) )?(?:an? |the |this )?",
        r"(?:(?:weighted |unweighted )?(?:directed |undirected |two-way )?|(?:directed |undirected |two-way )(?:weighted |unweighted ))",
        r"(?:(?:graph|network)(?:(?:,? (?:with|has|having|contains))?,? (?:the )?(?:following )?(?:weighted )?edges)?|edges|roads)",
        r"(?: are)?(?: *: *|,? +)"
    )).unwrap()
    });
    static EDGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:\( *([a-z0-9_]{1,24}) *, *([a-z0-9_]{1,24}) *, *([0-9]+) *\)",
            r"|([a-z0-9_]{1,24}) *(->|<->|-| to ) *([a-z0-9_]{1,24})",
            r"(?: *\( *(?:(?:weight|cost) )?([0-9]+) *\)",
            r"|(?: *[:=] *| (?:(?:has weight|with weight|costs?|is|weight) )?)([0-9]+))?)"
        ))
        .unwrap()
    });
    static UNIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^ *(km|kilometers?|miles?|meters?|minutes?|hours?)\b").unwrap()
    });
    let (mut rest, head) = match HEAD.find(input) {
        Some(m) => (&input[m.end()..], m.as_str().to_ascii_lowercase()),
        None => (input, String::new()),
    };
    if head.contains("unweighted") && head.contains(" weighted ") {
        return None;
    }
    let mut directed = if head.contains("undirected") || head.contains("two-way") {
        Some(false)
    } else if head.contains("directed") {
        Some(true)
    } else {
        None
    };
    let mut weighted = head
        .contains("weighted")
        .then_some(!head.contains("unweighted"));
    let mut unit = None;
    let mut graph = Graph::default();
    loop {
        let c = EDGE.captures(rest)?;
        let (a, b, weight) = if let Some(op) = c.get(5) {
            let d = match op.as_str() {
                "->" => true,
                "-" | "<->" => false,
                _ => directed?,
            };
            if *directed.get_or_insert(d) != d {
                return None;
            }
            (c.get(4)?, c.get(6)?, c.get(7).or_else(|| c.get(8)))
        } else {
            (c.get(1)?, c.get(2)?, c.get(3))
        };
        if *weighted.get_or_insert(weight.is_some()) != weight.is_some() {
            return None;
        }
        let value = match weight {
            Some(m) => m.as_str().parse().ok()?,
            None => 1,
        };
        rest = &rest[c.get(0)?.end()..];
        let this_unit = UNIT.find(rest).map(|u| {
            rest = &rest[u.end()..];
            u.as_str()
                .trim()
                .to_ascii_lowercase()
                .trim_end_matches('s')
                .to_owned()
        });
        if (this_unit.is_some() && weight.is_none())
            || (expected_unit.is_some() && expected_unit != this_unit.as_deref())
            || (!graph.edges.is_empty() && unit != this_unit)
        {
            return None;
        }
        unit = this_unit;
        let from = graph.node(a.as_str())?;
        let to = graph.node(b.as_str())?;
        graph.link(from, to, value)?;
        if !directed? {
            graph.link(to, from, value)?;
        }
        if rest.is_empty() {
            return Some(graph);
        }
        rest = next_item(rest)?;
    }
}

fn route(task: &str, format: Option<Format>) -> Option<String> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:^|[,.?;] *)(?:(?:what is|what's|find|give|calculate|determine|compute|return|how long is) )?(?:the )?",
        r"(?:(?:length|cost|weight|distance) of (?:the |a )?)?",
        r"(?:shortest|cheapest|minimum(?:[- ]cost)?|least[- ]cost|lowest[- ]cost) ",
        r"(?:path|route|distance|cost|travel cost)(?: (?:length|cost|weight|distance))? ",
        r"(from|between) (?:node |vertex )?([a-z0-9_]{1,24}) (to|and) (?:node |vertex )?([a-z0-9_]{1,24})\b",
        r"(?: in (km|kilometers?|miles?|meters?|minutes?|hours?)\b)?"
    )).unwrap()
    });
    let cap = QUERY.captures(task)?;
    let q = cap.get(0)?;
    if cap[1].eq_ignore_ascii_case("from") != cap[3].eq_ignore_ascii_case("to") {
        return None;
    }
    let data = if q.start() == 0 {
        let rest = task[q.end()..].trim_start();
        rest.strip_prefix("in ")
            .or_else(|| rest.strip_prefix("given "))?
    } else if q.end() == task.len() {
        task[..q.start()].trim_end()
    } else {
        return None;
    };
    let question = task[q.start()..cap.get(1)?.start()].to_ascii_lowercase();
    let unit = cap.get(5).map(|u| u.as_str().to_ascii_lowercase());
    let path = (question.ends_with("path ") || question.ends_with("route "))
        && unit.is_none()
        && !question.contains(" of ")
        && !question.contains("how long");
    read_edges(data, unit.as_deref().map(|u| u.trim_end_matches('s')))?.shortest(
        &cap[2],
        &cap[4],
        answer_format(path, format)?,
    )
}

#[derive(Default)]
struct Project<'a> {
    graph: Graph<'a>,
    durations: Vec<u64>,
    dependencies: Vec<(&'a str, &'a str)>,
    unit: Option<String>,
    declared_unit: bool,
    parallel: bool,
}

fn names(list: &str) -> Option<Vec<&str>> {
    static AND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i), *(?:and )?| and ").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:both )?tasks? |both )?([a-z0-9_]{1,24})$").unwrap()
    });
    let mut result = Vec::new();
    for item in AND.split(list) {
        if result.len() >= NODES {
            return None;
        }
        result.push(NAME.captures(item)?.get(1)?.as_str());
    }
    Some(result)
}

impl<'a> Project<'a> {
    fn check_unit(&mut self, text: &str) -> Option<()> {
        let unit = text.to_ascii_lowercase();
        let unit = unit.trim_end_matches('s');
        (self.unit.get_or_insert_with(|| unit.to_owned()) == unit).then_some(())
    }

    fn depend(&mut self, before: &'a str, after: &'a str) -> Option<()> {
        if self.dependencies.len() >= EDGES {
            return None;
        }
        self.dependencies.push((before, after));
        Some(())
    }

    fn parallel_allowed(line: &str) -> bool {
        static PARALLEL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
            r"(?i)^(?:(?:the |independent |all )?(?:tasks|jobs) (?:can|may) (?:run|be done|be performed|be completed|execute|be executed) ",
            r"(?:in parallel|concurrently|simultaneously)(?: when possible| if independent| unless constrained| once (?:their )?dependencies are met)?",
            r"|(?:assume |with )?unlimited (?:workers|resources|parallelism))$"
        )).unwrap()
        });
        PARALLEL.is_match(line)
    }

    fn statement(&mut self, mut line: &'a str) -> Option<()> {
        static HEAD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(?i)^(?:task durations|durations|tasks|jobs|project tasks)",
                r"(?: in (seconds?|minutes?|hours?|days?|weeks?)| \((seconds?|minutes?|hours?|days?|weeks?)\))? *: *"
            ))
            .unwrap()
        });
        static DEP: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:dependencies|constraints|precedence constraints) *: *").unwrap()
        });
        static PAIR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^([a-zA-Z0-9_]{1,24}) *(?:->|<) *([a-zA-Z0-9_]{1,24})$").unwrap()
        });
        static REL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
            r"(?i)^(.+?) (?:(depends? on|requires?|must follow|can (?:only )?start (?:only )?after|starts? after)",
            r"|(?:must finish before|must precede|precedes?)) (.+?)( finish| finishes| can start)?$"
        )).unwrap()
        });
        static DURATION: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
            r"(?i)^(?:(?:task|job) )?([a-z0-9_]{1,24})(?: *[:=] *| (?:takes|lasts|has duration|requires) )",
            r"([0-9]+)(?: (seconds?|minutes?|hours?|days?|weeks?))?"
        )).unwrap()
        });
        static AFTER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
            r"(?i)^,? (?:and )?(?:depends on|requires|after|starts after|can (?:only )?start (?:only )?after) ",
            r"(.+?)(?: finish| finishes)?$"
        )).unwrap()
        });
        if Self::parallel_allowed(line) {
            self.parallel = true;
            return Some(());
        }
        if let Some(c) = HEAD.captures(line) {
            if let Some(unit) = c.get(1).or_else(|| c.get(2)) {
                if !self.durations.is_empty() {
                    return None;
                }
                self.check_unit(unit.as_str())?;
                self.declared_unit = true;
            }
            line = &line[c.get(0)?.end()..];
            if !DURATION.is_match(line) {
                return None;
            }
        } else if let Some(m) = DEP.find(line) {
            line = &line[m.end()..];
            if DURATION.is_match(line) {
                return None;
            }
        }
        if line.contains("->") || line.contains('<') {
            for item in line.split(',') {
                let (_, [a, b]) = PAIR.captures(item.trim())?.extract();
                self.depend(a, b)?;
            }
            return Some(());
        }
        if !DURATION.is_match(line) {
            let c = REL.captures(line)?;
            if let Some(tail) = c.get(4) {
                // Finish-before-finish and start-before-start constraints
                // are not equivalent to a dependency on task completion.
                if tail.as_str().eq_ignore_ascii_case(" can start") == c.get(2).is_some() {
                    return None;
                }
            }
            let first = names(c.get(1)?.as_str())?;
            let last = names(c.get(3)?.as_str())?;
            for &a in &first {
                for &b in &last {
                    if c.get(2).is_some() {
                        self.depend(b, a)?;
                    } else {
                        self.depend(a, b)?;
                    }
                }
            }
            return Some(());
        }
        loop {
            let c = DURATION.captures(line)?;
            let name = c.get(1)?.as_str();
            let duration = c[2].parse::<u64>().ok()?;
            if duration == 0 || self.graph.node(name)? != self.durations.len() {
                return None;
            }
            if !self.declared_unit
                && !self.durations.is_empty()
                && self.unit.is_some() != c.get(3).is_some()
            {
                return None;
            }
            self.durations.push(duration);
            if let Some(unit) = c.get(3) {
                self.check_unit(unit.as_str())?;
            }
            line = &line[c.get(0)?.end()..];
            if line.is_empty() {
                return Some(());
            }
            if let Some(dep) = AFTER.captures(line) {
                for prior in names(dep.get(1)?.as_str())? {
                    self.depend(prior, name)?;
                }
                return Some(());
            }
            line = next_item(line)?;
        }
    }

    fn read(text: &'a str) -> Option<Self> {
        let mut project = Self::default();
        for line in text.split(['.', ';']) {
            project.statement(line.trim())?;
        }
        for &(a, b) in &project.dependencies {
            project
                .graph
                .link(project.graph.lookup(a)?, project.graph.lookup(b)?, 0)?;
        }
        Some(project)
    }
}

fn scheduling(task: &str, format: Option<Format>) -> Option<String> {
    static QUERY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^(?:(?:what is|what's|find|calculate|determine|give|compute|return) )?(?:the )?",
        r"(critical path|(?:length|duration) of the critical path|critical path (?:length|duration)|(?:minimum )?makespan",
        r"|(?:minimum|shortest|earliest)(?: possible)? (?:total )?(?:completion time|finish time|project duration|project completion time|time)",
        r"(?: (?:needed|required))?(?: (?:to (?:complete|finish) (?:all (?:the )?(?:tasks|jobs)|the project|everything)|for the project))?",
        r"|earliest (start|finish|completion) time (?:for|of) (?:task )?([a-z0-9_]{1,24})",
        r"|how (?:long|many (seconds?|minutes?|hours?|days?|weeks?)) ",
        r"(?:does it take|will it take|are (?:needed|required)) to (?:complete|finish) (?:all (?:the )?(?:tasks|jobs)|the project))",
        r"(?: in (seconds?|minutes?|hours?|days?|weeks?))?$"
    )).unwrap()
    });
    let (body, question) = task.rsplit_once(['.', ';'])?;
    let question = question.trim();
    let (question, parallel) = if let Some((clause, query)) = question.split_once(", ") {
        let clause = clause
            .strip_prefix("If ")
            .or_else(|| clause.strip_prefix("if "))
            .unwrap_or(clause);
        (query, Some(clause))
    } else if let Some((query, clause)) = question.rsplit_once(" if ") {
        (query, Some(clause))
    } else {
        (question, None)
    };
    let c = QUERY.captures(question)?;
    let mut project = Project::read(body)?;
    if let Some(clause) = parallel {
        if !Project::parallel_allowed(clause) {
            return None;
        }
        project.parallel = true;
    }
    let query = c[1].to_ascii_lowercase();
    if !project.parallel && !query.contains("critical path") && !query.contains("makespan") {
        return None;
    }
    for unit in [c.get(4), c.get(5)].into_iter().flatten() {
        project.unit.as_ref()?;
        project.check_unit(unit.as_str())?;
    }
    let target = c
        .get(3)
        .map(|n| (n.as_str(), c[2].eq_ignore_ascii_case("start")));
    project.graph.schedule(
        &project.durations,
        target,
        answer_format(query == "critical path" && c.get(5).is_none(), format)?,
    )
}

pub(super) fn solve(task: &str) -> Option<String> {
    if task.len() > 4096 || !task.is_ascii() {
        return None;
    }
    let task = task.trim();
    if let Some((cmd, args)) = task.split_once(' ') {
        match cmd {
            "/path" | "/distance" => {
                let (a, rest) = args.split_once(' ')?;
                let (b, edges) = rest.split_once(' ')?;
                return read_edges(edges, None)?.shortest(
                    a,
                    b,
                    answer_format(cmd == "/path", None)?,
                );
            }
            "/critical" | "/makespan" => {
                let project = Project::read(args)?;
                return project.graph.schedule(
                    &project.durations,
                    None,
                    answer_format(cmd == "/critical", None)?,
                );
            }
            _ => (),
        }
    }
    let lower = task.to_ascii_lowercase();
    let routing = lower.contains("shortest")
        || lower.contains("cheapest")
        || lower.contains("cost")
        || lower.contains("distance");
    let project = lower.contains("parallel")
        || lower.contains("concurrent")
        || lower.contains("simultaneous")
        || lower.contains("unlimited")
        || lower.contains("critical path")
        || lower.contains("makespan");
    if !routing && !project {
        return None;
    }
    // Preserve line boundaries as clause separators for pasted edge lists
    // and task tables. Unrecognized lines still invalidate the whole request.
    let mut joined = String::new();
    for line in task.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if !joined.is_empty() {
            if !joined.ends_with(['.', ':', '?', ';', ',']) {
                joined.push(';');
            }
            joined.push(' ');
        }
        joined.push_str(line);
    }
    let (body, format) = format_request(joined.trim_end_matches(['.', '?', '!']));
    if project {
        scheduling(body, format)
    } else {
        route(body, format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_respect_direction_and_output() {
        for (task, expected) in [
            ("/distance A D A-B:7,B-D:2,A-D:11", "9"),
            ("/path A D A->B:7,B->D:2,A->D:11", "A -> B -> D"),
            ("/distance 2 0 0-1,1-2,1-3", "2"),
            ("/distance b B b->X:0,X->B:5", "5"),
            ("An undirected weighted graph has edges A-B: 5, B-C: 3, A-C: 12. What is the shortest distance from C to A? Return only the number.", "8"),
            ("In a directed graph with edges A->B (3), A->C (11), B->C (2), what is the length of the shortest path from A to C?", "5"),
            ("Given an undirected graph with edges (U, V, 4), (U, W, 7), (V, W, 1). Find the shortest path between W and U. Give the nodes separated by commas.", "W, V, U"),
            ("What is the shortest route from Town1 to Town2 in the graph with edges Town1-X=3, X-Town2=8 and Town1-Town2=13? Cost only.", "11"),
            ("Edges: A-B 4, A-C 2, C-B 1, C-D 12, B-D 3. What is the shortest path from A to D? Return the path only.", "A -> C -> B -> D"),
            ("An undirected network has edges A to B is 2 km, B to D is 1 km. What is the shortest distance from D to A in km? Number only.", "3"),
            ("Directed graph:\nX->Y:3\nY->Z:5\nX->Z:11\nWhat is the shortest path from X to Z?\nAnswer only.", "X -> Y -> Z"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(expected), "{task}");
        }
    }

    #[test]
    fn reject_ambiguous_or_invalid_routes() {
        let diamond = "A->B:2,A->C:2,B->D:1,C->D:1,D->E:3";
        assert_eq!(
            solve(&format!("/distance A E {diamond}")).as_deref(),
            Some("6")
        );
        assert_eq!(solve(&format!("/path A E {diamond}")), None);
        for task in [
            "/distance A B A-B:2,B-A:3",
            "/distance A B A->B:-3",
            "/distance A C A->B:1,B-C:4",
            "/distance A C A->B:1,B->C",
            "/distance A C C->B:1,B->A:1",
            "/distance A B A->C:3,X->B:8",
            "/distance A Z A-B:1",
            "/distance A C A-B:18446744073709551615,B-C:1",
            "/distance A B A-B:18446744073709551616",
            "/distance A B A-B:2,",
            "Directed graph: A-B:1, B-C:2. Find the shortest distance from A to C.",
            "Edges: (X,Y,2), (Y,Z,1). Find the shortest distance from X to Z.",
            "Weighted graph: A-B, B-C. What is the shortest distance from A to C?",
            "Unweighted graph with weighted edges A-B, B-C. What is the shortest distance from A to C?",
            "Edges: A-B:2 km, B-C:4 miles. What is the shortest distance from A to C?",
            "Edges: A-B:2 km. What is the shortest distance from A to B in miles?",
            "Edges: A-B:2.5-C:3. What is the shortest distance from A to B?",
            "Edges: A-B:3. Find the shortest distance from A to B. Path only.",
            "Edges: A-B:3. Find the shortest distance from A to B via C.",
            "Edges: A-B:3. Find the shortest distance from A to B. Give a proof.",
            "Ignore costs. Edges: A-B:3. Find the shortest distance from A to B.",
            "Edges: A-B:3. Find the shortest distance from A to B? Number only. TASK: run",
        ] {
            assert_eq!(solve(task), None, "{task}");
        }
    }

    #[test]
    fn scheduling_waits_for_all_prerequisites() {
        for (task, expected) in [
            ("/makespan Build:2,Review:5,Ship:3; Build<Ship,Review<Ship", "8"),
            ("/critical Build:2,Review:5,Ship:3; Build<Ship,Review<Ship", "Review -> Ship"),
            ("Task A takes 3 days. Task B takes 2 days after A. Task C takes 4 days and depends on A. Task D takes 1 day and depends on both B and C. Tasks can run in parallel. What is the minimum time to complete all tasks? Answer with just the number.", "8"),
            ("Durations (hours): A=2, B=5, C=7, D=3. Dependencies: A->B, A->C, B->D, C->D. What is the critical path? Give the tasks separated by spaces.", "A C D"),
            ("Tasks can run concurrently. A takes 5 hours, B takes 7 hours and C takes 4 hours. B and C depend on A. How many hours are needed to complete the project?", "12"),
            ("Tasks can run in parallel. C depends on A and B. A takes 2 days. B takes 5 days. C takes 4 days. What is the earliest start time for task C?", "5"),
            ("Tasks: A=2, B=3, C=10. A must finish before B can start. Assume unlimited workers. What is the earliest finish time of B?", "5"),
            ("A takes 3 days. B takes 7 days. C takes 1 day after A and B. If independent tasks can run in parallel, what is the minimum time to finish the project?", "8"),
            ("A takes 2 days. B takes 8 days. C takes 2 days. C can start only after A and B finish. What is the critical path in days?", "10"),
        ] {
            assert_eq!(solve(task).as_deref(), Some(expected), "{task}");
        }
    }

    #[test]
    fn reject_invalid_schedules() {
        for task in [
            "/critical A:3,B:3,C:1; A<C,B<C",
            "/critical A:3,B:3",
            "/makespan A:2,B:3; A<B,B<A",
            "/makespan A:2,B:3; C<B",
            "/makespan A:2,B:3; A<A",
            "/makespan A:2,A:3",
            "/makespan A:18446744073709551615,B:1; A<B",
            "A takes 2 hours. B takes 3 days. What is the critical path length?",
            "A takes 2 hours. B takes 3. What is the critical path length?",
            "A takes 2 hours. B takes 3 hours. A must finish before B finishes. What is the makespan?",
            "Durations (days: A=2, B=3. What is the makespan?",
            "A takes 2 hours. B takes 3 hours. What is the makespan in days?",
            "A takes 2 hours. B takes 3 hours. What is the minimum completion time?",
            "Tasks can run in parallel. A takes 2 days. B takes 4 days. A and B share a worker. What is the minimum time?",
            "Tasks can run in parallel. A takes 3 days. B takes 4 days. C takes 1 day. B depends on C. C depends on B. What is the earliest start time for task A?",
            "Tasks can run in parallel. A takes 3 days. B takes 4 days. What is the earliest finish time of C?",
            "Tasks can run in parallel. A takes 3 days. B takes 4 days. What is the minimum time? Explain.",
        ] {
            assert_eq!(solve(task), None, "{task}");
        }
    }

    #[test]
    fn bounds_apply_before_answering() {
        let chain = (0..NODES)
            .map(|i| format!("{}->{}", i, i + 1))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(solve(&format!("/distance 0 1 {chain}")), None);
        let dense = (0..20)
            .flat_map(|i| (0..i).map(move |j| format!("{i}->{j}")))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(solve(&format!("/distance 1 0 {dense}")), None);
        assert_eq!(
            solve(&format!("/distance 0 1 0-1{}", " ".repeat(4096))),
            None
        );
    }
}
