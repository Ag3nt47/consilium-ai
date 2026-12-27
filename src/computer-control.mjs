const REF = /^\(computer-control ref ([^\s#)]+)#(\d+)\)$/;

export function isComputerControl(fence) {
  return fence?.closed === true && fence.lang === "computer-control";
}

export function isLocalControlRequest(event) {
  return event.kind === "message" && !["human", "consilium"].includes(event.sender) &&
    !event.via && !event.source_event;
}

export function parseComputerControl(code) {
  try {
    const value = JSON.parse(code);
    if (!value || typeof value !== "object" || Array.isArray(value) || typeof value.action !== "string") return null;
    return value;
  } catch {
    return null;
  }
}

export function computerControlLabel(code) {
  const action = parseComputerControl(code);
  if (!action) return { title: "Invalid computer control", detail: "The action JSON is invalid." };
  switch (action.action) {
    case "observe":
    case "inspect":
      return { title: "Read window controls", detail: String(action.reason ?? "") };
    case "press":
      return { title: `Press “${action.control ?? ""}”`, detail: String(action.reason ?? "") };
    case "type_text":
      return { title: `Type into “${action.control ?? ""}”`, detail: `“${String(action.text ?? "")}” · ${action.reason ?? ""}` };
    default:
      return { title: "Unsupported computer control", detail: String(action.reason ?? "") };
  }
}

export function computerControlRef(eventId, index) {
  return `(computer-control ref ${eventId}#${index})`;
}

export function deniedComputerControl(who, eventId, index) {
  return `Denied computer control from ${who}'s message.\n${computerControlRef(eventId, index)}`;
}

export function handledComputerControls(events) {
  const out = new Map();
  for (const event of events) {
    if (event.sender !== "human" || event.kind !== "message") continue;
    for (const line of event.text.split("\n")) {
      const match = REF.exec(line.trim());
      if (!match) continue;
      const denied = /^\s*Denied computer control/i.test(event.text);
      out.set(`${match[1]}#${match[2]}`, denied ? "denied" : "allowed");
    }
  }
  return out;
}

export function pendingComputerControls(events, handled, afterSeq) {
  if (afterSeq === null) return [];
  const out = [];
  for (const event of events) {
    if (event.seq <= afterSeq || !isLocalControlRequest(event) || !event.text.includes("```")) continue;
    let index = 0;
    const lines = event.text.split("\n");
    let open = null;
    for (let line = 0; line < lines.length; line += 1) {
      const text = lines[line].trim();
      if (open === null && text.startsWith("```")) {
        open = { lang: (text.slice(3).trim().split(/\s+/)[0] ?? "").toLowerCase(), start: line };
      } else if (open !== null && text === "```") {
        if (open.lang === "computer-control") {
          const key = `${event.id}#${index}`;
          if (!handled.has(key)) out.push(key);
        }
        index += 1;
        open = null;
      }
    }
  }
  return out;
}
