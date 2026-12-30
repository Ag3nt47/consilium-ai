// Where the boxes of a small graph stand: in ranks from left to right along its arrows, each box
// near the ones it is joined to. The same graph always gives the same picture.

/** Longest way to each node, with arrows that would close a circle left out of the count. */
function ranks(ids, edges) {
  const out = new Map(ids.map((id) => [id, []]));
  for (const { from, to } of edges) out.get(from).push(to);
  const state = new Map(), kept = new Map(ids.map((id) => [id, []])), order = [];
  for (const root of ids) {
    if (state.has(root)) continue;
    // Walked without recursion, so a long chain does not run out of stack.
    const path = [{ id: root, next: 0 }];
    state.set(root, "open");
    while (path.length) {
      const here = path[path.length - 1], to = out.get(here.id)[here.next++];
      if (to === undefined) { state.set(here.id, "done"); order.push(here.id); path.pop(); }
      else if (state.get(to) !== "open") {
        kept.get(here.id).push(to);
        if (!state.has(to)) { state.set(to, "open"); path.push({ id: to, next: 0 }); }
      }
    }
  }
  const rank = new Map(ids.map((id) => [id, 0]));
  for (const id of order.reverse()) for (const to of kept.get(id)) rank.set(to, Math.max(rank.get(to), rank.get(id) + 1));
  return rank;
}

export function layoutGraph(nodes, edges, { width = 132, height = 34, across = 56, down = 14 } = {}) {
  const ids = [...new Set(nodes.map((node) => node.id))], known = new Set(ids);
  const joined = edges.filter((edge) => known.has(edge.from) && known.has(edge.to) && edge.from !== edge.to);
  const rank = ranks(ids, joined), columns = [];
  for (const id of ids) (columns[rank.get(id)] ??= []).push(id);
  const near = new Map(ids.map((id) => [id, []]));
  for (const { from, to } of joined) { near.get(from).push(to); near.get(to).push(from); }
  const place = new Map();
  const number = () => columns.forEach((column) => column.forEach((id, index) => place.set(id, index - (column.length - 1) / 2)));
  number();
  // Each column is put in the order of its neighbours' middles, there and back, which undoes most crossings.
  for (let pass = 0; pass < 6; pass += 1) {
    const sweep = pass % 2 ? [...columns.keys()].reverse() : [...columns.keys()];
    for (const at of sweep) {
      const side = pass % 2 ? 1 : -1;
      const pull = new Map(columns[at].map((id) => {
        const there = near.get(id).filter((other) => Math.sign(rank.get(other) - at) === side);
        return [id, there.length ? there.reduce((sum, other) => sum + place.get(other), 0) / there.length : place.get(id)];
      }));
      columns[at] = columns[at].map((id, index) => ({ id, index })).sort((a, b) => pull.get(a.id) - pull.get(b.id) || a.index - b.index).map(({ id }) => id);
      number();
    }
  }
  const tallest = Math.max(1, ...columns.map((column) => column.length));
  const high = tallest * height + (tallest - 1) * down;
  // Room under the last row for an arrow that goes back.
  const under = joined.some((edge) => rank.get(edge.to) <= rank.get(edge.from)) ? 10 : 0;
  const boxes = new Map(ids.map((id) => [id, {
    id, rank: rank.get(id), x: rank.get(id) * (width + across), y: high / 2 + place.get(id) * (height + down) - height / 2, width, height,
  }]));
  return {
    width: columns.length ? columns.length * width + (columns.length - 1) * across : 0, height: ids.length ? high + under : 0,
    nodes: ids.map((id) => boxes.get(id)),
    edges: joined.map((edge) => {
      const a = boxes.get(edge.from), b = boxes.get(edge.to), y1 = a.y + height / 2, y2 = b.y + height / 2;
      const round = (value) => Math.round(value * 10) / 10;
      // An arrow that goes back leaves on the right, runs under the lowest box and comes in from
      // the left, through the gaps between the columns, so it never crosses a box.
      if (b.x <= a.x) {
        const right = round(a.x + width + 9), left = round(b.x - 9), low = round(high + 9);
        return { ...edge, back: true, d: `M${round(a.x + width)} ${round(y1)}H${right}V${low}H${left}V${round(y2)}H${round(b.x)}` };
      }
      const x1 = a.x + width, x2 = b.x, bend = Math.min(across, (x2 - x1) / 2);
      return { ...edge, back: false, d: `M${round(x1)} ${round(y1)}C${round(x1 + bend)} ${round(y1)} ${round(x2 - bend)} ${round(y2)} ${round(x2)} ${round(y2)}` };
    }),
  };
}

/** The node an arrow key goes to: along the arrows sideways, up and down inside a column. */
export function nextNode(key, at, laid) {
  const here = laid.nodes.find((node) => node.id === at);
  if (!here) return laid.nodes[0]?.id ?? null;
  const middle = (node) => Math.abs(node.y - here.y);
  const closest = (list) => list.sort((a, b) => middle(a) - middle(b))[0]?.id ?? null;
  if (key === "ArrowUp" || key === "ArrowDown") {
    return closest(laid.nodes.filter((node) => node.rank === here.rank && (key === "ArrowUp" ? node.y < here.y : node.y > here.y)));
  }
  if (key !== "ArrowLeft" && key !== "ArrowRight") return null;
  const forward = key === "ArrowRight";
  const joined = laid.edges.filter((edge) => !edge.back && (forward ? edge.from : edge.to) === at).map((edge) => (forward ? edge.to : edge.from));
  return closest(laid.nodes.filter((node) => joined.includes(node.id)))
    ?? closest(laid.nodes.filter((node) => node.rank === here.rank + (forward ? 1 : -1)));
}
