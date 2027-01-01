import { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api, type AgentInfo } from "./api";

/** This lives outside the settings popover so moving focus into the dialog won't dismiss it. */
export function LocalCheck({ agent, close }: { agent: AgentInfo; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState("");
  const [error, setError] = useState("");
  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  function dismiss() {
    dialog.current?.close();
    close();
  }

  async function check() {
    if (busy) return;
    setBusy(true);
    setError("");
    setReport("");
    try {
      setReport(await api.localModelCheck(agent.id));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return createPortal(
    <dialog ref={dialog} className="modal command-edit-dialog" aria-labelledby="local-check-title"
      onCancel={(event) => { event.preventDefault(); dismiss(); }}>
      <h2 id="local-check-title">Check {agent.name}</h2>
      <p>Check the model server, installed model, memory and disk on this computer.
        If the AI is on and idle, Consilium asks it to reply “ready”. Loading the model may take two minutes.</p>
      <p className="muted small">This sends no conversation or files. The report stays in this window.
        Checking won't start a server or change any settings.</p>
      {busy && <p role="status">Checking {agent.name}… Closing the window will discard the result.</p>}
      {error && <p role="alert" className="error">{error}</p>}
      {report && <div role="status" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{report}</div>}
      <div className="confirm-actions">
        <button type="button" className="btn" autoFocus onClick={dismiss}>Close</button>
        <button type="button" className="btn primary" disabled={busy} onClick={() => void check()}>
          {busy ? "Checking…" : report || error ? "Check again" : "Run check"}
        </button>
      </div>
    </dialog>,
    document.body,
  );
}
