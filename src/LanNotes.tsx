import { useCallback, useEffect, useRef, useState } from "react";
import { api, type LanNote, type LinkPeer } from "./api";

export function LanNotes({ peers, active, recipient, setRecipient }: {
  peers: LinkPeer[];
  active: boolean;
  recipient: string;
  setRecipient: (node: string) => void;
}) {
  // Switching computers must never move an unsent message to a different destination.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const text = drafts[recipient] ?? "";
  const setText = (value: string) => setDrafts((current) => ({ ...current, [recipient]: value }));
  const readingNow = useRef(false);
  const [readError, setReadError] = useState("");
  const [notes, setNotes] = useState<LanNote[]>([]);
  const [reading, setReading] = useState(false);
  const [sending, setSending] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [result, setResult] = useState<{ node: string; error: boolean; detail: string } | null>(null);
  const eligible = peers.filter((peer) => peer.connected && peer.supports_lan_notes);
  const selected = eligible.find((peer) => peer.node_id === recipient);
  const length = Array.from(text.trim()).length;

  const refresh = useCallback(async () => {
    if (readingNow.current) return;
    readingNow.current = true;
    setReading(true);
    try {
      setNotes(await api.linkLanNotes());
      setLoaded(true);
      setReadError("");
    } catch (failure) {
      setReadError(String(failure));
    } finally {
      readingNow.current = false;
      setReading(false);
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    void refresh();
    const timer = window.setInterval(refresh, 10_000);
    return () => window.clearInterval(timer);
  }, [active, refresh]);

  async function send() {
    if (!selected || !length || length > 1000 || sending) return;
    setSending(true);
    setResult(null);
    try {
      await api.linkSendLanNote(recipient, text.trim());
      setText("");
      setResult({ node: recipient, error: false, detail: `Note queued for ${selected.name}.` });
    } catch (failure) {
      setResult({ node: recipient, error: true, detail: String(failure) });
    } finally {
      setSending(false);
    }
  }

  return (
    <section className="lan-notes small" aria-label="LAN notes">
      <strong>LAN notes</strong>
      <p className="muted small">Send a note directly to a linked computer. Notes stay outside council conversations.</p>
      <label className="row gap-sm">
        Recipient
        <select value={recipient} disabled={sending || eligible.length === 0} onChange={(event) => setRecipient(event.target.value)}>
          <option value="">Choose a computer</option>
          {recipient && !selected && <option value={recipient} disabled>Previous computer is unavailable</option>}
          {eligible.map(({ node_id, name }) => <option key={node_id} value={node_id}>{name} · {node_id.slice(0, 10)}</option>)}
        </select>
      </label>
      {eligible.length === 0 && <p className="muted small">Connect a computer with LAN notes support to send.</p>}
      <textarea aria-label="LAN note" rows={3} value={text} disabled={sending || !selected} placeholder="Choose a recipient, then write a note"
        onChange={(event) => { setText(event.target.value); setResult(null); }} />
      {length > 1000 && <p className="muted small">Notes are limited to 1,000 characters.</p>}
      <div className="row wrap gap-sm">
        <button type="button" className="btn small" disabled={!selected || !length || length > 1000 || sending} onClick={send}>
          {sending ? "Queuing note…" : "Send LAN note"}
        </button>
        <span className="muted">{length} / 1,000</span>
        <button type="button" className="btn small ghost" disabled={reading} onClick={refresh}>
          {reading ? "Reading notes…" : "Refresh received notes"}
        </button>
      </div>
      {readError && <p role="alert">Could not refresh the inbox. {readError}</p>}
      {result?.node === recipient && <p role={result.error ? "alert" : "status"}>{result.detail}</p>}
      {loaded && !readError && notes.length === 0 && <p className="muted small">No received notes yet.</p>}
      {notes.length > 0 && (
        <ul className="link-notes">
          {notes.map((note) => (
            <li key={note.id}>
              <strong>{note.source}</strong>{" · "}
              <time>{new Date(note.sent_at).toLocaleString()}</time>
              <p>{note.text}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
