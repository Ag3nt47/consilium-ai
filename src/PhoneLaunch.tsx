import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useEngine, sentence } from "./features/backend";
import { answerLaunch, launchQuestion, type PhoneRequest } from "./phone-launch.mjs";
import "./phone-launch.css";

const read = () => invoke<PhoneRequest | null>("phone_launch_pending");

/** Mounted only by the main desktop webview. A signal asks for a fresh read, never a decision. */
export function PhoneLaunch() {
  const { data, loading, error, refresh } = useEngine(read, "phone-launch-changed", []);
  const [busy, setBusy] = useState(false);
  const [answered, setAnswered] = useState("");
  const [notice, setNotice] = useState("");
  const submitting = useRef(false);
  const revision = useRef(0);
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const [, tick] = useState(0);
  const now = Date.now();
  const question = data && data.id !== answered && !error ? launchQuestion(data, now) : null;
  const key = question && data ? JSON.stringify([data.id, data.target, data.expires_ms]) : null;

  // Superseded reads and dismissed dialogs invalidate any check that is still in flight.
  useLayoutEffect(() => {
    revision.current++;
    return () => { revision.current++; };
  }, [key, loading]);
  useLayoutEffect(() => {
    const panel = dialog.current;
    if (!panel || !key) return;
    panel.showModal();
    heading.current?.focus();
    return () => panel.close();
  }, [key]);
  useEffect(() => {
    if (!key || !data) return;
    const timer = window.setTimeout(() => tick((value) => value + 1), Math.min(1000, Math.max(0, data.expires_ms - Date.now())));
    return () => window.clearTimeout(timer);
  }, [key, data, now]);
  useEffect(() => {
    const reload = () => void refresh();
    window.addEventListener("focus", reload);
    return () => window.removeEventListener("focus", reload);
  }, [refresh]);
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(""), 6500);
    return () => window.clearTimeout(timer);
  }, [notice]);

  async function answer(approve: boolean) {
    if (submitting.current || !data || !question || loading || !dialog.current?.open) return;
    submitting.current = true;
    setBusy(true);
    setNotice("");
    const at = revision.current;
    try {
      const result = await answerLaunch(data, approve, read,
        () => revision.current === at && !!dialog.current?.open,
        (answer) => invoke<string>("phone_launch_decide", answer));
      if (result !== null) setAnswered(data.id);
      setNotice(result ?? "The phone request changed or expired. No decision was sent.");
    } catch (reason) {
      setNotice(`Could not confirm the phone request. ${sentence(reason)}`);
    } finally {
      await refresh();
      submitting.current = false;
      setBusy(false);
    }
  }

  if (error) return <div className="toast phone-launch-notice" role="alert">
    Could not check phone requests. {error}{" "}
    <button className="btn small-btn" type="button" disabled={loading} onClick={() => void refresh()}>Retry</button>
  </div>;
  if (!question || !key || !data) return notice ? <div className="toast phone-launch-notice" role="status">{notice}</div> : null;
  return (
    <dialog key={key} ref={dialog} className="modal phone-launch" aria-labelledby="phone-launch-title"
      aria-describedby="phone-launch-info" aria-busy={busy}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Enter" || (event.repeat && event.key === " ")) event.preventDefault();
      }}
      onCancel={(event) => { event.preventDefault(); void answer(false); }}>
      <p className="muted small">Phone request · Expires in {Math.ceil((data.expires_ms - now) / 1000)} s</p>
      <h2 ref={heading} id="phone-launch-title" tabIndex={-1}>{question}</h2>
      <p id="phone-launch-info">Your linked phone requested this action. Approval applies once.</p>
      {notice && <p role="status">{notice}</p>}
      <div className="row end">
        {(busy || loading) && <span className="muted small" role="status">{busy ? "Confirming…" : "Checking…"}</span>}
        <button className="btn ghost" type="button" disabled={busy || loading} onClick={() => void answer(false)}>Dismiss</button>
        <button className="btn primary" type="button" disabled={busy || loading} onClick={() => void answer(true)}>Approve</button>
      </div>
    </dialog>
  );
}
