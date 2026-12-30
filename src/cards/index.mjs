// Kinds of card beside the nineteen of genui.mjs. A kind is one file here and one body:
//
//   src/cards/gauge.mjs        export const gauge = { type: "gauge", guidance, example, refused, make };
//   src/cards/gauge.card.tsx   export default function GaugeCard({ data, ... }: CardBodyProps)
//
// `make(kit)` gets the readers genui.mjs checks every card with and returns `{ label, actions,
// check, text }`, the same four things the nineteen have. `guidance` is what an AI is told about
// the kind, and it belongs in the feature's own guide (guides.rs), never in the prompt of every
// request. `example` is a payload that passes and `refused` one that must not; the tests try both.
//
// Then the kind is named once in the list below and once in index.d.mts. Nothing else changes.

import { decision } from "./decision.mjs";
import { heatmap } from "./heatmap.mjs";
import { network } from "./network.mjs";

/** In the order of the alphabet. */
export const EXTRA_KINDS = [
  decision,
  heatmap,
  network,
];

/** The kinds as genui.mjs reads them. A kind may never take the name of one of `taken`. */
export function extraWidgetTypes(kit, taken = {}, kinds = EXTRA_KINDS) {
  const types = {};
  for (const kind of kinds) {
    if (Object.hasOwn(taken, kind.type) || Object.hasOwn(types, kind.type)) throw new Error(`Two kinds of card are called ${kind.type}.`);
    types[kind.type] = kind.make(kit);
  }
  return types;
}
