// A browser plan as rows of a form, and back. The engine reads the JSON and has the last word on
// what is allowed (src-tauri/src/web_agent/plan.rs); this only has to be the same shape.

/** Every step there is: its key in the plan, its words, and its one or two fields. */
export const STEPS = [
  { kind: "open", label: "Open", first: "Address", hint: "http://localhost:5173/" },
  { kind: "click", label: "Click", first: "What it is called", hint: "Sign up", second: "nth", secondLabel: "Which, if several", number: true, optional: true },
  { kind: "fill", label: "Type into", first: "Field", hint: "Name", second: "text", secondLabel: "Text" },
  { kind: "choose", label: "Choose in", first: "List", hint: "Plan", second: "option", secondLabel: "Option" },
  { kind: "press", label: "Press", first: "Key", hint: "Enter" },
  { kind: "wait", label: "Wait for", first: "Text", hint: "Loaded" },
  { kind: "expect", label: "Check it shows", first: "Text", hint: "Welcome" },
  { kind: "expect_gone", label: "Check it is gone", first: "Text", hint: "Error" },
  { kind: "expect_address", label: "Check the address", first: "Part of it", hint: "/home" },
  { kind: "expect_response", label: "Check an answer", first: "Part of its address", hint: "/api/join", second: "status", secondLabel: "Status", number: true, optional: true },
  { kind: "size", label: "Page size", first: "Width", hint: "390", secondLabel: "Height" },
  { kind: "shot", label: "Take a picture", first: "Its name", hint: "front" },
];
const known = (kind) => STEPS.find((step) => step.kind === kind);

/** The rows of a plan, or null when it is not one. */
export function rowsOf(json) {
  let plan;
  try { plan = JSON.parse(json); } catch { return null; }
  if (!Array.isArray(plan?.steps)) return null;
  const rows = [];
  for (const step of plan.steps) {
    const kind = STEPS.find((one) => step && Object.hasOwn(step, one.kind));
    if (!kind) return null;
    const value = step[kind.kind];
    if (kind.kind === "size") rows.push({ kind: "size", a: String(value?.[0] ?? ""), b: String(value?.[1] ?? "") });
    else rows.push({ kind: kind.kind, a: String(value ?? ""), b: kind.second && step[kind.second] !== undefined ? String(step[kind.second]) : "" });
  }
  return { rows, also: Array.isArray(plan.also) ? plan.also.map(String).join(", ") : "" };
}

/** The plan the rows say, as the engine reads it. */
export function planOf({ rows, also }) {
  const steps = rows.map(({ kind, a, b }) => {
    const step = known(kind), first = a.trim(), second = b.trim();
    if (kind === "size") return { size: [Number(first) || 0, Number(second) || 0] };
    if (!step.second || (step.optional && !second)) return { [kind]: first };
    return { [kind]: first, [step.second]: step.number ? Number(second) || 0 : second };
  });
  const places = also.split(/[\s,]+/).filter(Boolean);
  return JSON.stringify(places.length ? { steps, also: places } : { steps }, null, 1);
}
