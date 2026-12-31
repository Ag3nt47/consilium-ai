import { useState, type ReactNode } from "react";
import { sentence } from "../backend";
import { Lamp, type Tone } from "./Badge";

/**
 * A question only the person can answer: something that runs, installs, spends or leaves this
 * computer. It shows the exact command or destination, never a summary of it. "Approve once" is
 * for this one time; "Always allow" is offered only where `onAlways` can keep that promise.
 */
export function ApprovalRow({ title, exact, why, risk = "normal", approve = "Approve once", deny = "Deny", onOnce, onAlways, onDeny }: {
  title: ReactNode;
  /** The command, address, path or price as it will be used. */
  exact?: string;
  why?: ReactNode;
  risk?: "normal" | "high";
  approve?: string;
  deny?: string;
  onOnce: () => unknown;
  onAlways?: () => unknown;
  onDeny: () => unknown;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // One answer: the buttons rest while it is on its way, and come back if it did not arrive.
  const answer = async (give: () => unknown) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try { await give(); } catch (reason) { setError(sentence(reason)); } finally { setBusy(false); }
  };
  const tone: Tone = risk === "high" ? "bad" : "warn";
  return (
    <div className="kit kit-approval" data-tone={tone} role="group" aria-label={typeof title === "string" ? title : "Your approval"} aria-busy={busy}>
      <div className="kit-approval-title"><Lamp tone={tone} /><strong>{title}</strong></div>
      {why && <p className="kit-note">{why}</p>}
      {exact && <pre className="kit-exact" tabIndex={0}>{exact}</pre>}
      <div className="kit-row">
        <button type="button" className="btn" disabled={busy} onClick={() => void answer(onOnce)}>{approve}</button>
        {onAlways && <button type="button" className="btn ghost" disabled={busy} onClick={() => void answer(onAlways)}>Always allow</button>}
        <button type="button" className="btn ghost" disabled={busy} onClick={() => void answer(onDeny)}>{deny}</button>
      </div>
      {error && <p className="kit-error" role="alert">{error}</p>}
    </div>
  );
}
