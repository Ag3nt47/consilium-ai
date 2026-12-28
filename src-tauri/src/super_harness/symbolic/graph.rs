//! Parse explicit adjacency lists and small road networks. For route counts
//! require a DAG, then carry which optional waypoints have been visited.
use super::{count, number_format, unique};

#[derive(Default)]
struct Network {
    names: Vec<String>,
    edges: Vec<Vec<(usize, u64)>>,
    size: usize,
}

impl Network {
    fn id(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|s| s == name)
    }
    fn vertex(&mut self, name: &str) -> Option<usize> {
        if let Some(i) = self.id(name) {
            return Some(i);
        }
        if self.names.len() >= 64
            || !(1..=24).contains(&name.len())
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return None;
        }
        self.names.push(name.to_owned());
        self.edges.push(Vec::new());
        Some(self.names.len() - 1)
    }
    fn add(&mut self, a: &str, b: &str, w: u64) -> Option<()> {
        let i = self.vertex(a)?;
        let j = self.vertex(b)?;
        if i == j || self.size >= 256 || self.edges[i].iter().any(|e| e.0 == j) {
            return None;
        }
        self.edges[i].push((j, w));
        self.size += 1;
        Some(())
    }
    fn distance(&self, source: &str, target: &str, delay: u64) -> Option<String> {
        let start = self.id(source)?;
        let goal = self.id(target)?;
        let mut visited = [false; 64];
        let mut cost = [u64::MAX; 64];
        cost[start] = 0;
        loop {
            let u = (0..self.names.len())
                .filter(|&i| !visited[i] && cost[i] != u64::MAX)
                .min_by_key(|&i| cost[i])?;
            if u == goal {
                return Some(cost[u].to_string());
            }
            visited[u] = true;
            for &(v, weight) in &self.edges[u] {
                let next =
                    cost[u]
                        .checked_add(weight)?
                        .checked_add(if u == start { 0 } else { delay })?;
                cost[v] = cost[v].min(next);
            }
        }
    }
    fn reachable(&self, start: usize, skip: Option<(usize, usize)>) -> usize {
        let mut seen = [false; 64];
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(u) = stack.pop() {
            for &(v, _) in &self.edges[u] {
                if !seen[v] && skip != Some((u, v)) && skip != Some((v, u)) {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        seen.iter().filter(|&&v| v).count()
    }
    fn bridge(&self, a: usize, b: usize) -> Option<String> {
        if a + b != self.names.len()
            || self.reachable(0, None) != a + b
            || self.names.iter().any(|n| n.len() != 1)
        {
            return None;
        }
        let mut cuts = Vec::new();
        for (u, edges) in self.edges.iter().enumerate() {
            for &(v, _) in edges {
                if u >= v {
                    continue;
                }
                let size = self.reachable(u, Some((u, v)));
                if size == a || size == b {
                    let mut pair = [self.names[u].as_str(), self.names[v].as_str()];
                    pair.sort_unstable();
                    cuts.push(pair.concat());
                }
            }
        }
        unique(cuts)
    }
    fn order(&self, descending: bool) -> Option<Vec<usize>> {
        let mut pending = [0usize; 64];
        for &(v, _) in self.edges.iter().flatten() {
            pending[v] += 1;
        }
        let mut output = Vec::new();
        for _ in &self.names {
            let ready = (0..self.names.len()).filter(|&u| pending[u] == 0);
            let next = if descending {
                ready.max_by_key(|&u| &self.names[u])
            } else {
                ready.min_by_key(|&u| &self.names[u])
            }?;
            output.push(next);
            pending[next] = usize::MAX;
            for &(v, _) in &self.edges[next] {
                pending[v] -= 1;
            }
        }
        Some(output)
    }
    fn route_count(
        &self,
        start: &str,
        goal: &str,
        x: &str,
        y: &str,
        condition: &str,
    ) -> Option<String> {
        let a = self.id(start)?;
        let b = self.id(goal)?;
        let (x, y) = (self.id(x)?, self.id(y)?);
        if x == y {
            return None;
        }
        let flag = |v| {
            if v == x {
                1
            } else if v == y {
                2
            } else {
                0
            }
        };
        let mut paths = [[0u64; 4]; 64];
        paths[a][flag(a)] = 1;
        for u in self.order(false)? {
            for &(v, _) in &self.edges[u] {
                for (bits, num) in paths[u].into_iter().enumerate() {
                    let dst = &mut paths[v][bits | flag(v)];
                    *dst = dst.checked_add(num)?;
                }
            }
        }
        let [neither, only_x, only_y, both] = paths[b];
        let one = only_x.checked_add(only_y)?;
        Some(
            match condition {
                "avoid visiting both" | "do not visit both" | "avoid both" => {
                    neither.checked_add(one)?
                }
                "visit both" => both,
                "visit exactly one of" => one,
                "visit neither" => neither,
                _ => return None,
            }
            .to_string(),
        )
    }
}

fn compact_edges(text: &str, weighted: bool) -> Option<Network> {
    let mut graph = Network::default();
    let items = text.replace(", and ", ", ").replace(" and ", ", ");
    for edge in items.split([',', ';']) {
        let c = rule!(r"([a-z])(?: *[-:] *)?([a-z])(?:(?: *[:=] *| +)([0-9]+))?")
            .captures(edge.trim())?;
        if c.get(3).is_some() != weighted {
            return None;
        }
        let w = if weighted { c[3].parse().ok()? } else { 1 };
        graph.add(&c[1], &c[2], w)?;
        graph.add(&c[2], &c[1], w)?;
    }
    Some(graph)
}

pub(super) fn undirected(question: &str, spec: &str) -> Option<String> {
    let (intro, data) = question.split_once(':')?;
    let mut lines = data.trim().split(". ");
    let edges = lines.next()?;
    let mut query = lines.next()?;
    if let Some(c) = rule!(
        r"(?:the |only |the only )?(?:[a-z]+ ",
        r")?(?:links|trails|paths|roads|edges|routes) (?:are |are all ",
        r")?(?:two-way|undirected|bidirectional)",
        r",? with (?:these |the following )?(?:[a-z]+ ",
        r")?(?:times|costs|distances) in ",
        r"(minutes?|seconds?|hours?|miles?|km)"
    )
    .captures(intro)
    {
        if !number_format(spec) {
            return None;
        }
        let unit = c[1].trim_end_matches('s');
        let graph = compact_edges(edges, true)?;
        let mut delay = 0;
        if let Some(d) = rule!(
            r"(?:add|allow|include) ([a-z0-9]+) ([a-z]+)(?: for [a-z]+(?: ",
            r"[a-z]+){0,3})? ",
            r"(?:at|for|per) (?:each |every )?intermediate ",
            r"(?:stop|marker|node|town|point|vertex|station|junction)"
        )
        .captures(query)
        {
            if d[2].trim_end_matches('s') != unit {
                return None;
            }
            delay = count(&d[1])? as u64;
            query = lines.next()?;
        }
        let q = rule!(
            r"how many ([a-z]+) (?:does|will) the ",
            r"(?:fastest|quickest|shortest|cheapest) ",
            r"(?:trip|path|route|journey) from ([a-z]) to ([a-z]) ",
            r"(?:take|cost|require|cover)"
        )
        .captures(query)?;
        if lines.next().is_some() || q[1].trim_end_matches('s') != unit {
            return None;
        }
        return graph.distance(&q[2], &q[3], delay);
    }
    if !rule!(
        r"(?:[a-z]+ are (?:linked|joined|connected) by (?:these |the ",
        r"following )?)?(?:two-way|bidirectional|undirected) ",
        r"(?:cables|links|roads|edges|connections)(?: only)?"
    )
    .is_match(intro)
    {
        return None;
    }
    if !rule!(
        r"(?:give|return|reply with|write|output) (?:only )?(?:the ",
        r")?(?:two )?(?:[a-z]+ )?letters (?:in )?alphabetical(?: ",
        r"order)? (?:with no|without) spaces"
    )
    .is_match(spec)
    {
        return None;
    }
    if rule!(r"[a-z]+ can (?:pass|travel) through any number of [a-z]+").is_match(query) {
        query = lines.next()?;
    }
    let c = rule!(
        r"which (?:single )?(?:cable|link|road|edge|connection)(?: ",
        r"failure| removal)? (?:would |will )?(?:split|divide|separate) ",
        r"(?:the )?(?:network|graph|system) ",
        r"into (?:two )?(?:connected )?(?:parts|groups|components) of ",
        r"(?:size )?([a-z0-9]+) and ([a-z0-9]+)(?: [a-z]+)?"
    )
    .captures(query)?;
    if lines.next().is_some() {
        return None;
    }
    compact_edges(edges, false)?.bridge(count(&c[1])?, count(&c[2])?)
}

pub(super) fn routes(question: &str, spec: &str) -> Option<String> {
    let spec = spec
        .strip_prefix("Visiting just one or neither is fine. ")
        .unwrap_or(spec);
    if !number_format(spec) {
        return None;
    }
    let (rules, query) = question.rsplit_once(". ")?;
    let q = rule!(
        r"how many (?:different |distinct )?(?:routes|paths) from ",
        r"([a-z]) to ([a-z]) ",
        r"(avoid visiting both|avoid both|do not visit both|visit ",
        r"both|visit exactly one of|visit neither) ([a-z]) (and|or|nor) ",
        r"([a-z])(?: on (?:the same|one) (?:trip|path|route))?"
    )
    .captures(query)?;
    let condition = q[3].to_ascii_lowercase();
    if &q[5] != "and"
        && !(condition == "visit neither" && &q[5] == "nor")
        && !(condition == "visit exactly one of" && &q[5] == "or")
    {
        return None;
    }
    let mut graph = Network::default();
    let transitions = rules
        .replace(", and from ", ", from ")
        .replace(", from ", ". from ");
    for sentence in transitions.split(". ") {
        let c = rule!(
            r"(?:(?:a|an|the) [a-z]+ (?:can |may ",
            r")?(?:goes|go|moves|move|travels|travel) )?from ([a-z]) ",
            r"(?:it (?:can |may )?(?:go|move|travel) )?(?:only )?to ",
            r"([a-z](?:(?:,? or |, )[a-z])*)"
        )
        .captures(sentence)?;
        for to in c[2]
            .split([',', ' '])
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("or"))
        {
            graph.add(&c[1], to, 1)?;
        }
    }
    graph.route_count(&q[1], &q[2], &q[4], &q[6], &condition)
}

// Read only dictionary-of-list notations. A tuple carries a destination and
// unsigned edge weight. A bare label in a dependency list points to a parent.
fn label(s: &str) -> Option<&str> {
    let s = s.trim();
    let s = if s.starts_with(['\'', '"']) {
        s[1..].strip_suffix(s.chars().next()?)?
    } else {
        s
    };
    (!s.is_empty() && s.len() <= 24 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(s)
}
fn parse_map(data: &str, weighted: bool) -> Option<Network> {
    let mut graph = Network::default();
    let mut rows = Vec::new();
    let mut rest = data.trim();
    while !rest.is_empty() {
        let (key, values) = rest.split_once(':')?;
        let key = label(key)?;
        if rows.contains(&key) {
            return None;
        }
        rows.push(key);
        graph.vertex(key)?;
        let (mut list, tail) = values.trim_start().strip_prefix('[')?.split_once(']')?;
        list = list.trim();
        if !weighted && !list.is_empty() {
            for dep in list.split(',') {
                graph.add(label(dep)?, key, 1)?;
            }
        } else {
            while !list.is_empty() {
                let (tuple, tail) = list.strip_prefix('(')?.split_once(')')?;
                let (name, weight) = tuple.split_once(',')?;
                graph.add(key, label(name)?, weight.trim().parse().ok()?)?;
                list = tail.trim();
                if !list.is_empty() {
                    list = list.strip_prefix(',')?.trim();
                }
            }
        }
        rest = tail.trim();
        if !rest.is_empty() {
            rest = rest.strip_prefix(',')?.trim();
        }
    }
    (graph.names.len() == rows.len() && rows.len() >= 2).then_some(graph)
}

pub(super) fn mapping(intro: &str, body: &str) -> Option<String> {
    let (name, body) = body.split_once('=')?;
    let name = label(name)?;
    let (data, rest) = body.trim_start().strip_prefix('{')?.split_once('}')?;
    if let Some(q) = rule!(
        r"(?:for (?:a|an|the) [a-z]+(?: [a-z]+){0,2}, )?(?:what ",
        r"is|find|calculate) the (?:minimum|shortest|lowest) (?:total ",
        r")?(?:distance|cost|path length|weight) from ([a-z0-9_]+) to ",
        r"([a-z0-9_]+)\? ",
        r"(.+?)\. (?:each tuple is a directed edge|directed edges) ",
        r"\((?:to|destination), *(?:cost|weight|distance)\)(?:\. ",
        r"missing edges are unavailable)?"
    )
    .captures(intro)
    {
        if !rest.trim().is_empty() || !number_format(&q[3]) {
            return None;
        }
        return parse_map(data, true)?.distance(&q[1], &q[2], 0);
    }
    let c = rule!(
        r"(?:simulate|run|trace) (?:an? |the )?(?:[a-z]+ ",
        r"){0,3}(?:system|scheduler|build|order) where ",
        r"([a-z_]+)\[([a-z_]+)\] (?:lists|contains) (?:all |its ",
        r")?prerequisites\. ",
        r"(?:give|return|output) (?:only )?(?:the )?letters of the ",
        r"(?:execution|build) order (?:joined together,? ",
        r")?(?:without|with no) spaces"
    )
    .captures(intro)?;
    if &c[1] != name {
        return None;
    }
    let steps = rest.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let plan = rule!(
        r"while unfinished ([a-z]+) remain: ([a-z_]+) = all unfinished ",
        r"([a-z]+) whose prerequisites are finished ",
        r"([a-z_]+) = alphabetically (first|last) member of ([a-z_]+) ",
        r"(?:run|execute) ([a-z_]+) and mark it finished"
    )
    .captures(&steps)?;
    if plan[1] != plan[3] || plan[2] != plan[6] || plan[4] != plan[7] || plan[4] != c[2] {
        return None;
    }
    let graph = parse_map(data, false)?;
    if graph
        .names
        .iter()
        .any(|n| n.len() != 1 || !n.as_bytes()[0].is_ascii_uppercase())
    {
        return None;
    }
    Some(
        graph
            .order(plan[5].eq_ignore_ascii_case("last"))?
            .into_iter()
            .map(|v| graph.names[v].as_str())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_and_waypoints() {
        let source = "From A to B or C. From B to C or D. From C to D. How many paths from A to D ";
        for (query, n) in [
            ("avoid visiting both B and C", 2),
            ("visit both B and C", 1),
            ("visit exactly one of B or C", 2),
        ] {
            assert_eq!(
                routes(&format!("{source}{query}"), "Only digits"),
                Some(n.to_string())
            );
        }
        assert!(routes(
            "From A to B. From B to A or C. How many paths from A to C avoid both A and B",
            "Give digits only"
        )
        .is_none());
    }

    #[test]
    fn maps_and_failure_analysis() {
        let g = parse_map(
            "'foo': [('bar',2), ('baz',3)], 'bar':[('baz',4)], 'baz':[]",
            true,
        )
        .unwrap();
        assert_eq!(g.distance("foo", "baz", 0).as_deref(), Some("3"));
        assert_eq!(g.distance("bar", "foo", 0), None);
        let g = compact_edges("AB 1, BC 1, AC 4", true).unwrap();
        assert_eq!(g.distance("A", "C", 1).as_deref(), Some("3"));
        assert_eq!(g.distance("A", "C", 3).as_deref(), Some("4"));
        assert_eq!(
            compact_edges("BA, BC, CD, DE", false).unwrap().bridge(2, 3),
            None
        );
        assert_eq!(
            compact_edges("BA, BC, CD", false)
                .unwrap()
                .bridge(2, 2)
                .as_deref(),
            Some("BC")
        );
        assert!(parse_map("A:[X], B:[]", false).is_none());
        assert!(parse_map("A:[B], B:[A]", false)
            .unwrap()
            .order(false)
            .is_none());
        assert!(parse_map("A:[('B',1)], B:[], A:[]", true).is_none());
    }
}
