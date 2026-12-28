import { useEffect, useRef, useState } from "react";
import { api } from "./api";

export function UpdateRepository({ current, saved, close }: {
  current: string | null;
  saved: (repository: string | null) => void;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [repository, setRepository] = useState(current ?? "");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const modal = dialog.current!;
    modal.showModal();
    return () => modal.close();
  }, []);

  async function save(value: string | null) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const result = await api.setUpdateRepository(value);
      if (value && !result) throw new Error("Could not verify your GitHub repository.");
      saved(result);
      close();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return <dialog ref={dialog} className="update-repository" aria-labelledby="update-source-title"
    onCancel={(event) => { event.preventDefault(); if (!busy) close(); }}>
    <form onSubmit={(event) => { event.preventDefault(); void save(repository.trim()); }}>
      <h3 id="update-source-title">Consilium updates</h3>
      <p>Choose a public repository you own that publishes Consilium installers. Sign in to GitHub CLI on this computer first.</p>
      <label>GitHub owner and repository
        <input value={repository} onChange={(e) => setRepository(e.target.value)} placeholder="owner/repository"
          spellCheck={false} autoComplete="off" required disabled={busy} autoFocus />
      </label>
      <small>This computer will check that repository for releases and build status. Only choose builds you trust.</small>
      {error && <p role="alert" className="error">{error}</p>}
      <div className="row wrap">
        <button className="btn" type="submit" disabled={busy || !repository.trim()}>{busy ? "Verifying…" : "Verify and save"}</button>
        {current && <button type="button" className="btn ghost" disabled={busy} onClick={() => void save(null)}>Disconnect</button>}
        <button type="button" className="link" disabled={busy} onClick={close}>Cancel</button>
      </div>
    </form>
  </dialog>;
}
