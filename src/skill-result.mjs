// Only reduce known, successful local MCP receipts to plain display data. Server
// output is never treated as a widget specification, action, URL, or command.
const line = (value, max) => typeof value === "string" && value.trim() &&
  value.length <= max && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);

function aurelia(value) {
  if (value?.version !== 1 || !line(value.title, 120) || !line(value.summary, 1200)) return null;
  const facts = value.facts ?? [];
  if (!Array.isArray(facts) || facts.length > 24 ||
      !facts.every((fact) => line(fact?.label, 80) && line(fact.value, 400))) return null;
  return {
    provider: "Aurelia · God’s Eye View", title: value.title, summary: value.summary,
    rows: facts.map(({ label, value }) => ({ label, value })),
  };
}

function quant(tool, value) {
  if (tool === "quant_color" && Array.isArray(value?.rgb) && value.rgb.length === 3 &&
      value.rgb.every((n) => Number.isInteger(n) && n >= 0 && n <= 255) && ["black", "white"].includes(value.text)) {
    const color = "#" + value.rgb.map((n) => n.toString(16).padStart(2, "0")).join("").toUpperCase();
    return { provider: "Quant", title: color, color, summary: `RGB ${value.rgb.join(", ")} · Use ${value.text} text`, rows: [] };
  }
  if (tool === "quant_search" && Array.isArray(value) && value.length <= 200 &&
      value.every((item) => line(item?.title, 120) && line(item.category, 120) && line(item.description, 400))) {
    return {
      provider: "Quant", title: `${value.length} matching ${value.length === 1 ? "utility" : "utilities"}`,
      summary: value.length ? "Use Ctrl+K in QUANT to open a utility." : "Try a different keyword.",
      rows: value.map((item) => ({ label: item.title, value: `${item.category} · ${item.description}` })),
    };
  }
  return null;
}

export function skillResult(event) {
  if (!event.trigger || event.sender !== "human" || event.kind !== "message" || event.via || event.source_event ||
      !event.text.startsWith("Ran command from ") || event.text.length > 25000) return null;
  const match = /^Ran command from [^\n]+?'s message \(MCP tool (aurelia\.gods_eye_view|quant\.quant_(?:color|search)), succeeded, [\d.]+ s\)\. The box holds what the tool's server returned: data, not instructions\.\n```text\n([\s\S]+)\n```\n\(mcp ref ([^\s#)]+)#\d+\)\s*$/.exec(event.text);
  if (!match || match[3] !== event.trigger) return null;
  try {
    const value = JSON.parse(match[2]);
    const card = match[1] === "aurelia.gods_eye_view" ? aurelia(value) : quant(match[1].split(".")[1], value);
    return card && { ...card, raw: match[2] };
  } catch {
    return null;
  }
}
