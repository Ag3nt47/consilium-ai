import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { promptKey } from "./quick-prompt.mjs";
import "./quick-prompt.css";

export function QuickPrompt() {
  const editor = useRef<HTMLTextAreaElement>(null);
  const submitting = useRef(false);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const focus = () => editor.current?.focus();
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, []);

  async function finish(action: "add" | "cancel") {
    if (submitting.current || (action === "add" && !text.trim())) return;
    submitting.current = true;
    setBusy(true);
    setError("");
    try {
      await invoke("finish_quick_prompt", { text: action === "add" ? text : null });
    } catch (reason) {
      setError(String(reason));
      submitting.current = false;
      setBusy(false);
      editor.current?.focus();
    }
  }

  return (
    <main className="quick-prompt" aria-busy={busy}
      onKeyDown={(event) => {
        const action = promptKey(event.nativeEvent);
        if (!action || (action === "add" && event.target !== editor.current)) return;
        event.preventDefault();
        void finish(action);
      }}>
      <label htmlFor="quick-note">Add to the current draft</label>
      <textarea id="quick-note" ref={editor} autoFocus spellCheck={false} readOnly={busy}
        placeholder="Write a message to review in Consilium…" aria-describedby="quick-help"
        value={text} onChange={(event) => setText(event.target.value)} />
      <p id="quick-help">Enter adds without sending · Shift+Enter for a new line · Esc cancels</p>
      {error && <p role="alert">{error}</p>}
      <footer>
        <button type="button" disabled={busy} onClick={() => void finish("cancel")}>Cancel</button>
        <button type="button" disabled={busy || !text.trim()} onClick={() => void finish("add")}>
          {busy ? "Closing…" : "Add to draft"}
        </button>
      </footer>
    </main>
  );
}
