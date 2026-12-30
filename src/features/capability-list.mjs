// The switches as the engine reports them. The engine is the only authority: whatever cannot be
// read is off, and nothing the window stored itself ever makes a switch look on.

const text = (value) => (typeof value === "string" ? value.trim() : "");

/** Reads an answer of `features_list`. An entry without an id is left out; `on` must be exactly true. */
export function readFeatures(answer) {
  if (!Array.isArray(answer)) return [];
  const seen = new Set(), list = [];
  for (const raw of answer) {
    const id = text(raw?.id);
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const needs = Array.isArray(raw.needs) ? raw.needs.map(text).filter(Boolean).join(", ") : text(raw.needs);
    list.push({ id, on: raw.on === true, title: text(raw.title) || id, note: text(raw.note), pane: text(raw.pane), needs, widens_ai: raw.widens_ai === true });
  }
  return list;
}

/**
 * `list` with the one switch that was just turned taken from the engine's answer. Two turned at once
 * are answered in any order, and the older answer still has the other one as it was before.
 */
export function takeSwitch(list, id, answer) {
  const mine = answer.find((entry) => entry.id === id);
  return mine ? list.map((entry) => (entry.id === id ? mine : entry)) : list;
}

/** The browser demo's own engine for the switches: it starts with every one off, and remembers clicks. */
export function demoEngine(entries) {
  let list = readFeatures(entries).map((entry) => ({ ...entry, on: false }));
  return {
    list: () => list,
    set(id, on) {
      if (!list.some((entry) => entry.id === id)) throw new Error(`There is no switch called ${id}.`);
      list = list.map((entry) => (entry.id === id ? { ...entry, on: on === true } : entry));
      return list;
    },
  };
}
