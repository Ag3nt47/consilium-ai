import { useState } from "react";
import { sentence } from "../backend";
import { REASONS, rate, type Shown } from "./api";

/** Good or not, and for a no one reason if the person wants to give one. Pressing the same button again takes it back. */
export function Rating({ conversation, answer, changed }: { conversation: string; answer: Shown; changed: () => void }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const say = async (good: boolean | null, reason: string | null = null) => {
    setBusy(true); setProblem("");
    try { await rate({ conversation, event: answer.event, good, reason }); changed(); } catch (error) { setProblem(sentence(error)); } finally { setBusy(false); }
  };
  return (
    <div className="kit-row">
      <button type="button" className="btn small-btn" disabled={busy} aria-pressed={answer.good === true} onClick={() => void say(answer.good === true ? null : true)}>Good</button>
      <button type="button" className="btn small-btn" disabled={busy} aria-pressed={answer.good === false} onClick={() => void say(answer.good === false ? null : false)}>Not good</button>
      {answer.good === false && (
        <select aria-label="Reason" disabled={busy} value={answer.reason ?? ""} onChange={(event) => void say(false, event.target.value || null)}>
          <option value="">No reason</option>{Object.entries(REASONS).map(([id, title]) => <option key={id} value={id}>{title}</option>)}
        </select>
      )}
      {problem && <span className="kit-error" role="alert">{problem}</span>}
    </div>
  );
}
