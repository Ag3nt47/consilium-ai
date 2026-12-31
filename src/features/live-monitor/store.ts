// Listens from the moment the window opens, so that the monitor has something to say when it is
// opened. It writes nothing to disk and asks the engine for nothing.
import { onDraft, onEvent, onTurn } from "../../api";
import { fresh, hearAnswer, hearDraft, hearTurn, type Measured } from "./measure.mjs";

let state = fresh();
export const since = Date.now();
export const measured = (): Measured => state;

export function listen(): () => void {
  const all = [
    onTurn((turn) => { state = hearTurn(state, turn, Date.now()); }),
    onDraft((draft) => { state = hearDraft(state, draft, Date.now()); }),
    onEvent((event) => { state = hearAnswer(state, event, Date.now()); }),
  ];
  return () => { for (const one of all) void one.then((stop) => stop()).catch(() => undefined); };
}
