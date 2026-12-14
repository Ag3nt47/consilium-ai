import { useId, useLayoutEffect, useRef, useState } from "react";

export function CommandEditDialog({ original, shell, opener, busy, onClose, onRun }: {
  original: string;
  shell: string;
  opener: HTMLButtonElement;
  busy: boolean;
  onClose: () => void;
  onRun: (code: string) => Promise<boolean>;
}) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const editorRef = useRef<HTMLTextAreaElement>(null);
  const submitting = useRef(false);
  const [code, setCode] = useState(original);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  useLayoutEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    dialog.showModal();
    editorRef.current?.focus();
    return () => {
      dialog.close();
      if (opener.isConnected && !opener.disabled) opener.focus({ preventScroll: true });
    };
  }, [opener]);

  async function submit() {
    if (submitting.current || busy || !code.trim()) return;
    submitting.current = true;
    setPending(true);
    setError("");
    try {
      if (await onRun(code)) onClose();
    } catch (error) {
      setError(String(error));
    } finally {
      submitting.current = false;
      setPending(false);
      requestAnimationFrame(() => editorRef.current?.focus());
    }
  }

  return (
    <dialog
      ref={dialogRef}
      className="modal command-edit-dialog"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        if (!submitting.current) onClose();
      }}
    >
      <h2 id={titleId}>Edit command</h2>
      <form aria-busy={pending} onSubmit={(event) => { event.preventDefault(); void submit(); }}>
        <label className="command-edit-field">
          {shell} command
          <textarea
            ref={editorRef}
            value={code}
            onChange={(event) => setCode(event.target.value)}
            readOnly={pending}
            rows={9}
            wrap="off"
            spellCheck={false}
          />
        </label>
        {error && <p className="error small" role="alert">{error}</p>}
        {busy && !pending && <p className="muted small" role="status">This command is already running.</p>}
        <div className="row end">
          <button type="button" className="btn ghost" disabled={pending} onClick={onClose}>Cancel</button>
          <button type="submit" className="btn primary" disabled={pending || busy || !code.trim()}>
            {pending ? "Working…" : "Run edited"}
          </button>
        </div>
      </form>
    </dialog>
  );
}
