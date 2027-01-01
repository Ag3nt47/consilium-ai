import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { quickPromptKeys, quickPromptOffer } from "./quick-prompt.mjs";
import "./quick-prompt.css";

export function QuickPrompt() {
  const editor = useRef<HTMLTextAreaElement>(null);
  const submitting = useRef(false);
  const [keys] = useState(quickPromptKeys);
  const offer = useRef<ReturnType<typeof quickPromptOffer> | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const focus = () => editor.current?.focus();
    window.addEventListener("focus", focus);
    window.addEventListener("blur", keys.reset);
    return () => {
      window.removeEventListener("focus", focus);
      window.removeEventListener("blur", keys.reset);
    };
  }, [keys]);

  async function finish(action: "add" | "cancel") {
    if (submitting.current || (action === "add" && !text.trim())) return;
    submitting.current = true;
    setBusy(true);
    setError("");
    try {
      const pending = action === "add" ? (offer.current = quickPromptOffer(offer.current, text)) : null;
      await invoke("finish_quick_prompt", { text: pending?.text ?? null, id: pending?.id ?? null });
    } catch (reason) {
      setError(String(reason));
      submitting.current = false;
      setBusy(false);
      editor.current?.focus();
    }
  }

  return (
    <main className="quick-prompt" aria-busy={busy}
      onBlur={keys.reset} onCompositionStart={keys.reset}
      onKeyDown={(event) => {
        const action = keys.press(event.nativeEvent);
        if (!action) return;
        event.preventDefault();
        if (action === "cancel") void finish("cancel");
      }}
      onKeyUp={(event) => {
        if (!keys.release(event.nativeEvent)) return;
        event.preventDefault();
        if (event.target === editor.current) void finish("add");
        else if (event.target instanceof HTMLButtonElement) event.target.click();
      }}>
      <label htmlFor="quick-note">Add to the current draft</label>
      <textarea id="quick-note" ref={editor} autoFocus spellCheck={false} readOnly={busy}
        placeholder="Write a message to review in Consilium…" aria-describedby="quick-help"
        value={text} onChange={(event) => { offer.current = null; setText(event.target.value); }} />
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
