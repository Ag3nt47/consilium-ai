// Where everything stands in the 3D view. The same input always gives the same places, so a
// project looks the same each time it is opened.

const GOLDEN = Math.PI * (3 - Math.sqrt(5));
/** More than this is neither readable nor quick: the best connected are drawn. */
export const MOST = 700;

/** Point `at` of `of` spread evenly over a ball's surface. */
const around = (at, of, radius) => {
  const y = of < 2 ? 0 : 1 - (2 * at) / (of - 1), ring = Math.sqrt(Math.max(0, 1 - y * y));
  return [Math.cos(GOLDEN * at) * ring * radius, y * radius, Math.sin(GOLDEN * at) * ring * radius];
};
const short = (text, most) => (text.length > most ? `${text.slice(0, most - 1).trimEnd()}…` : text);
const groupsOf = (nodes) => {
  const counts = new Map();
  for (const node of nodes) counts.set(node.group, (counts.get(node.group) ?? 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).map(([name, count]) => ({ name, count }));
};

/** The part of the project a file belongs to: at most its first two folders. */
export const partOf = (path) => path.split("/").slice(0, -1).slice(0, 2).join("/") || "top of the project";

/** Files near the files they use, each part of the project a cluster. */
export function layoutCode({ files, uses }) {
  const used = files.map(() => 0);
  for (const [from, to] of uses) { used[from] += 1; used[to] += 1; }
  const chosen = files.map((_, at) => at).sort((a, b) => used[b] - used[a] || files[b].lines - files[a].lines || a - b).slice(0, MOST).sort((a, b) => a - b);
  const place = new Map(chosen.map((at, now) => [at, now]));
  const nodes = chosen.map((at) => {
    const { path, lines } = files[at];
    return { id: path, label: path.split("/").pop(), detail: `${path}, ${lines} lines`, group: partOf(path), size: Math.min(2.4, 0.5 + Math.sqrt(lines) / 18 + used[at] / 40) };
  });
  const edges = uses.filter(([from, to]) => place.has(from) && place.has(to)).map(([from, to]) => [place.get(from), place.get(to)]);
  const groups = groupsOf(nodes), spread = 6 + Math.cbrt(nodes.length) * 3;
  const seen = new Map(), centre = new Map(groups.map((group, at) => [group.name, groups.length < 2 ? [0, 0, 0] : around(at, groups.length, spread)]));
  const at = nodes.map((node) => {
    const before = seen.get(node.group) ?? 0, count = groups.find((group) => group.name === node.group).count, middle = centre.get(node.group);
    seen.set(node.group, before + 1);
    return around(before, count, 1.6 * Math.cbrt(count)).map((value, axis) => value + middle[axis]);
  });
  // Files that use each other are drawn together, and nothing stands on something else.
  for (let round = 0; round < 50; round += 1) {
    const push = at.map(() => [0, 0, 0]), heat = 1 - round / 50;
    for (let a = 0; a < at.length; a += 1) for (let b = a + 1; b < at.length; b += 1) {
      const [x, y, z] = [at[a][0] - at[b][0], at[a][1] - at[b][1], at[a][2] - at[b][2]], apart = x * x + y * y + z * z + 0.05;
      if (apart > 90) continue;
      const force = 1.5 / apart;
      for (const [axis, way] of [x, y, z].entries()) { push[a][axis] += way * force; push[b][axis] -= way * force; }
    }
    for (const [a, b] of edges) for (let axis = 0; axis < 3; axis += 1) {
      const way = (at[b][axis] - at[a][axis]) * 0.018;
      push[a][axis] += way; push[b][axis] -= way;
    }
    for (let one = 0; one < at.length; one += 1) for (let axis = 0; axis < 3; axis += 1) at[one][axis] += Math.max(-1.5, Math.min(1.5, push[one][axis])) * heat;
  }
  return { nodes: nodes.map((node, one) => ({ ...node, x: at[one][0], y: at[one][1], z: at[one][2] })), edges, groups, hidden: files.length - nodes.length };
}

/** Commits up a trunk, newest on top; each line of work beside it at its own angle. */
export function layoutHistory({ commits }) {
  const place = new Map(commits.map((commit, at) => [commit.id, at]));
  // Which commit each lane waits for. A lane is free again when its line of work has joined.
  const lanes = [], names = [], nodes = [], edges = [];
  commits.forEach((commit, at) => {
    let lane = lanes.indexOf(commit.id);
    if (lane < 0) { lane = lanes.indexOf(null); if (lane < 0) lane = lanes.length; names[lane] = commit.refs[0] ?? (lane ? "joined work" : "main line"); }
    lanes.forEach((waits, one) => { if (waits === commit.id) lanes[one] = null; });
    commit.parents.forEach((parent, nth) => {
      if (place.has(parent)) edges.push([at, place.get(parent)]);
      if (nth === 0) lanes[lane] = parent;
      else if (!lanes.includes(parent)) { const free = lanes.indexOf(null), to = free < 0 ? lanes.length : free; lanes[to] = parent; names[to] = "joined work"; }
    });
    if (!commit.parents.length) lanes[lane] = null;
    const away = lane ? 2.2 + 0.9 * Math.sqrt(lane) : 0;
    nodes.push({
      id: commit.id, label: commit.refs[0] ?? short(commit.subject, 34), detail: `${commit.subject}. ${commit.by}, ${new Date(commit.ts).toLocaleString()}${commit.refs.length ? `. ${commit.refs.join(", ")}` : ""}`,
      group: names[lane], size: commit.refs.length ? 1.15 : commit.parents.length > 1 ? 0.95 : 0.7,
      x: Math.cos(GOLDEN * lane) * away, y: ((commits.length - 1) / 2 - at) * 1.1, z: Math.sin(GOLDEN * lane) * away,
    });
  });
  return { nodes, edges, groups: groupsOf(nodes), hidden: 0 };
}

/**
 * Who answered whom. Each speaker has a column and time runs down. A line goes to the newest
 * earlier message of everyone a message names; one that names nobody answers whoever asked last.
 */
export function layoutDebate(events, nameOf) {
  const said = events.filter((event) => event.kind === "message" && event.sender !== "consilium" && event.text.trim()).slice(-MOST);
  const speakers = [...new Set(said.map((event) => event.sender))];
  const newest = new Map(), nodes = [], edges = [];
  let asked = -1;
  said.forEach((event, at) => {
    const column = speakers.indexOf(event.sender), turn = (2 * Math.PI * column) / Math.max(1, speakers.length), away = speakers.length < 2 ? 0 : 3 + speakers.length * 0.6;
    const low = event.text.toLowerCase();
    const named = event.sender === "human" ? [] : speakers.filter((one) => one !== event.sender && one !== "human" && newest.has(one) && (low.includes(`@${one.toLowerCase()}`) || low.includes(`@${nameOf(one).toLowerCase()}`)));
    for (const one of named) edges.push([at, newest.get(one)]);
    if (!named.length && event.sender !== "human" && asked >= 0) edges.push([at, asked]);
    nodes.push({
      id: event.id, label: `${nameOf(event.sender)}: ${short(event.text.replace(/[`*#>|]+/g, "").replace(/\s+/g, " ").trim(), 30)}`, detail: short(event.text.trim(), 600), group: nameOf(event.sender), sender: event.sender,
      size: Math.min(2, 0.6 + Math.sqrt(event.text.length) / 40), x: Math.cos(turn) * away, y: ((said.length - 1) / 2 - at) * 1.3, z: Math.sin(turn) * away,
    });
    newest.set(event.sender, at);
    if (event.sender === "human") asked = at;
  });
  return { nodes, edges, groups: groupsOf(nodes), hidden: 0 };
}

/** What a node is joined to, by its place: what it leads to, and what leads to it. */
export function neighbours(edges, at) {
  const to = [], from = [];
  for (const [a, b] of edges) { if (a === at) to.push(b); else if (b === at) from.push(a); }
  return { to, from };
}
