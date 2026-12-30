// Things and what joins them, laid out by Consilium: services, modules, people, sources.
const TONES = ["plain", "good", "busy", "info", "warn", "bad", "off"];

export const network = {
  type: "network",
  guidance: `"network": things and the arrows between them: {"nodes":[{"id":"api","label":"API","note":"3 instances","tone":"good"}],"edges":[{"from":"web","to":"api","label":"calls"}]}. tone is ${TONES.join(", ")} (optional). At most 40 nodes and 80 edges, and every edge names two nodes. Consilium lays it out; the human can click a node to see what it is joined to. For parts of one whole with a status use "tree".`,
  example: { nodes: [{ id: "web", label: "Web app" }, { id: "api", label: "API", note: "3 instances", tone: "good" }, { id: "db", label: "Database", tone: "warn" }], edges: [{ from: "web", to: "api", label: "calls" }, { from: "api", to: "db" }] },
  refused: { nodes: [{ id: "web", label: "Web app" }], edges: [{ from: "web", to: "api" }] },
  make: ({ isObject, line, bad, idList }) => ({
    label: "Network",
    actions: {},
    check(data) {
      const nodes = idList(data.nodes, 40, "node", (raw, id) => {
        const label = line(raw.label, 60);
        if (raw.tone !== undefined && !TONES.includes(raw.tone)) return `A node's tone is one of ${TONES.join(", ")}.`;
        return label ? { id, label, note: line(raw.note, 160), tone: raw.tone ?? "plain" } : "Each node needs a label.";
      });
      if (!nodes.ok) return nodes;
      if (!Array.isArray(data.edges ?? []) || (data.edges ?? []).length > 80) return bad("A network holds at most 80 edges.");
      const known = new Set(nodes.list.map((node) => node.id)), edges = [];
      for (const raw of data.edges ?? []) {
        if (!isObject(raw) || !known.has(raw.from) || !known.has(raw.to)) return bad("Each edge names two nodes of the network, in `from` and `to`.");
        if (raw.from !== raw.to) edges.push({ from: raw.from, to: raw.to, label: line(raw.label, 40) });
      }
      return { ok: true, data: { nodes: nodes.list, edges } };
    },
    text(data) {
      const name = new Map(data.nodes.map((node) => [node.id, node.label]));
      return [...data.nodes.map((node) => (node.note ? `${node.label}: ${node.note}` : node.label)), ...data.edges.map((edge) => `${name.get(edge.from)} ${edge.label || "to"} ${name.get(edge.to)}`)];
    },
  }),
};
