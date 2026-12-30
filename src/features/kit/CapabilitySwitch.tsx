import { useEffect, useRef, useState, type ReactNode } from "react";
import { useCapability } from "../capabilities";
import { ApprovalRow } from "./ApprovalRow";
import { giveFocusBack } from "./focus";
import { Switch } from "./Switch";

/**
 * One switch of the engine, by its id. Its words come from the engine's list unless a feature
 * gives better ones. It shows "on" only after the engine has saved it, and one that lets the AIs
 * do more than before asks a second time, saying so.
 */
export function CapabilitySwitch({ id, label, note }: { id: string; label?: ReactNode; note?: ReactNode }) {
  const { info, known, read, on, saving, error, set } = useCapability(id);
  const [asking, setAsking] = useState(false);
  const said = note ?? info?.note;
  return (
    <div className="kit-capability" data-capability={id}>
      <Switch on={on} busy={saving} disabled={!known} label={label ?? info?.title ?? id}
        note={<>{said}{said && " "}{info?.needs && <>Needs: {info.needs}. </>}Off unless you turn it on.</>}
        onChange={(next) => { if (next && info?.widens_ai) setAsking(true); else { setAsking(false); void set(next); } }} />
      {asking && !on && <WidensAsk title={info?.title ?? id} onYes={async () => { await set(true); setAsking(false); }} onNo={() => setAsking(false)} />}
      {read && !known && <p className="kit-note">{error ? `The switches could not be read: ${error}` : "This version's engine does not have this switch yet."}</p>}
      {known && error && <p className="kit-error" role="alert">That was not saved: {error}</p>}
    </div>
  );
}

/** The second question for a switch that widens what the AIs may do. Its safe answer gets the focus. */
export function WidensAsk({ title, onYes, onNo }: { title: string; onYes: () => unknown; onNo: () => unknown }) {
  const ask = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null, box = ask.current;
    box?.querySelector<HTMLElement>(".kit-row button:last-of-type")?.focus();
    // Answered with a button that is gone now, the focus goes back to the switch.
    return () => { if (document.activeElement === document.body || box?.contains(document.activeElement)) giveFocusBack(before); };
  }, []);
  return <div ref={ask}><ApprovalRow title={`Turn on “${title}”?`} approve="Turn on" deny="Keep it off" onOnce={onYes} onDeny={onNo}
    why="This lets the AIs do something they cannot do now. You can turn it off again at any time." /></div>;
}
