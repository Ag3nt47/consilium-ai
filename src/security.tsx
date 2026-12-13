import { useEffect, useState } from "react";
import { dateAndTime } from "./fmt";
import { api, type QuarantineStatus, type SecurityCenterStatus, type SecurityScannerStatus, type SecurityScanStatus } from "./api";
import { securityReviewPrompt } from "./security-review.mjs";
import { TypedText } from "./typed";

function when(ms: number): string {
  return ms ? dateAndTime(ms) : "Never";
}

function bytes(value: number): string {
  if (value >= 1024 * 1024 * 1024) return `${(value / (1024 * 1024 * 1024)).toFixed(1)} GB`;
  if (value >= 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(1)} MB`;
  if (value >= 1024) return `${Math.ceil(value / 1024)} KB`;
  return `${value} B`;
}

const STATE_LABEL: Record<SecurityScannerStatus["state"], string> = {
  idle: "Ready",
  running: "Scanning",
  clean: "No known indicators",
  attention: "Review needed",
  unavailable: "Unavailable",
  error: "Scan incomplete",
};

function Progress({ label, value, estimated = false }: { label: string; value: number; estimated?: boolean }) {
  const percent = Math.max(0, Math.min(100, Math.round(value)));
  return (
    <div className="security-progress">
      <div className="security-progress-label">
        <span>{label}{estimated ? " (estimated)" : ""}</span>
        <b>{percent}%</b>
      </div>
      <div
        className="security-progress-track"
        role="progressbar"
        aria-label={`${label}${estimated ? ", estimated" : ""}`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
      >
        <span style={{ width: `${percent}%` }} />
      </div>
    </div>
  );
}

function ScannerCard({ scanner, reviewing, onReview }: {
  scanner: SecurityScannerStatus;
  reviewing: boolean;
  onReview: (scanner: SecurityScannerStatus) => void;
}) {
  const finished = !["idle", "running"].includes(scanner.state);
  return (
    <article className={`security-scanner-card state-${scanner.state}`}>
      <header>
        <h3>{scanner.name}</h3>
        <span className="security-scanner-state">{STATE_LABEL[scanner.state]}</span>
      </header>
      <Progress label="Whole scan" value={scanner.overall_percent} />
      <Progress label={`Current task · ${scanner.current_task}`} value={scanner.task_percent} estimated={scanner.progress_estimated} />
      <p className="security-summary">{scanner.summary}</p>
      {scanner.findings.length > 0 && (
        <details className="security-findings">
          <summary>{scanner.findings.length} item{scanner.findings.length === 1 ? "" : "s"} to review</summary>
          <ul>{scanner.findings.map((finding, index) => <li key={`${index}-${finding}`}>{finding}</li>)}</ul>
        </details>
      )}
      <div className="security-explainability">
        <b>Explainability</b>
        <p><TypedText text={scanner.explanation} enabled={scanner.state !== "idle"} /></p>
      </div>
      {scanner.report_path && <div className="muted small security-report">Private report: {scanner.report_path}</div>}
      {finished && (
        <button type="button" className="btn ghost small-btn" disabled={reviewing} onClick={() => onReview(scanner)}>
          {reviewing ? "Sending to council…" : "Ask council to explain…"}
        </button>
      )}
    </article>
  );
}

function SecurityCenter({ close, onReview }: { close: () => void; onReview?: (prompt: string) => Promise<void> }) {
  const [status, setStatus] = useState<SecurityCenterStatus | null>(null);
  const [note, setNote] = useState("");
  const [starting, setStarting] = useState(false);
  const [reviewing, setReviewing] = useState<string | null>(null);
  const [quarantine, setQuarantine] = useState<QuarantineStatus>({ entries: [], total_size: 0, network_blocks: [] });
  const [quarantineOpen, setQuarantineOpen] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [blockedSelected, setBlockedSelected] = useState<Set<string>>(new Set());
  const [quarantineBusy, setQuarantineBusy] = useState(false);

  const reloadQuarantine = () => api.securityQuarantineStatus().then(setQuarantine).catch((error) => setNote(String(error)));

  useEffect(() => {
    let disposed = false;
    let timer = 0;
    const poll = async () => {
      try {
        const next = await api.securityCenterStatus();
        if (disposed) return;
        setStatus(next);
        if (!next.running) void reloadQuarantine();
        timer = window.setTimeout(poll, next.running ? 600 : 5_000);
      } catch (error) {
        if (!disposed) {
          setNote(String(error));
          timer = window.setTimeout(poll, 5_000);
        }
      }
    };
    void poll();
    void reloadQuarantine();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, []);

  const start = async () => {
    setStarting(true);
    setNote("");
    try {
      setStatus(await api.securityCenterStart());
    } catch (error) {
      setNote(String(error));
    } finally {
      setStarting(false);
    }
  };

  const review = async (scanner: SecurityScannerStatus) => {
    if (!onReview) {
      setNote("Open a conversation with at least one council member before asking for an AI review.");
      return;
    }
    setReviewing(scanner.id);
    setNote("");
    try {
      await onReview(securityReviewPrompt(scanner));
    } catch (error) {
      setNote(String(error));
    } finally {
      setReviewing(null);
    }
  };

  const restore = async (overwrite = false) => {
    const ids = [...selected];
    if (!ids.length) return;
    setQuarantineBusy(true);
    setNote("");
    try {
      const next = await api.securityQuarantineRestore(ids, overwrite);
      setQuarantine(next);
      setSelected(new Set());
    } catch (error) {
      const message = String(error);
      if (!overwrite && message.includes("RESTORE_CONFLICTS:")) {
        const paths = (message.split("RESTORE_CONFLICTS:", 2)[1] ?? "the original location")
          .split("\n")
          .filter(Boolean);
        const shown = paths.slice(0, 12).map((path) => `• ${path}`).join("\n");
        const more = paths.length > 12 ? `\n• and ${paths.length - 12} more` : "";
        if (window.confirm(`${paths.length} restore destination${paths.length === 1 ? "" : "s"} now contain other items:\n\n${shown}${more}\n\nQuarantine every conflicting item as a reversible backup, then restore the selected items?`)) {
          setQuarantineBusy(false);
          await restore(true);
          return;
        }
      } else {
        setNote(message);
      }
    } finally {
      setQuarantineBusy(false);
    }
  };

  const permanentlyDelete = async () => {
    const chosen = quarantine.entries.filter((entry) => selected.has(entry.id));
    if (!chosen.length) return;
    const size = chosen.reduce((sum, entry) => sum + entry.size, 0);
    if (!window.confirm(`Permanently delete ${chosen.length} quarantined item${chosen.length === 1 ? "" : "s"} (${bytes(size)})? This cannot be undone.`)) return;
    setQuarantineBusy(true);
    setNote("");
    try {
      setQuarantine(await api.securityQuarantineDelete(chosen.map((entry) => entry.id)));
      setSelected(new Set());
    } catch (error) {
      setNote(String(error));
    } finally {
      setQuarantineBusy(false);
    }
  };

  const unblock = async () => {
    const ids = [...blockedSelected];
    if (!ids.length) return;
    if (!window.confirm(`Undo ${ids.length} selected network block${ids.length === 1 ? "" : "s"}? The endpoints will be reachable again.`)) return;
    setQuarantineBusy(true);
    setNote("");
    try {
      setQuarantine(await api.securityNetworkUnblock(ids));
      setBlockedSelected(new Set());
    } catch (error) {
      setNote(String(error));
    } finally {
      setQuarantineBusy(false);
    }
  };

  return (
    <div className="modal-backdrop security-center-backdrop" onClick={close}>
      <section className="modal security-center-modal" role="dialog" aria-modal="true" aria-labelledby="security-center-title" onClick={(event) => event.stopPropagation()}>
        <header className="security-center-header">
          <div>
            <h2 id="security-center-title">Check PC Security</h2>
            <p className="muted small">
              Starting asks once for temporary administrator access, then all three scanners run together.
              Their own high-confidence rules quarantine actionable hits automatically; AI explanations never choose what is changed.
            </p>
          </div>
          <button type="button" className="btn ghost" onClick={close}>Close</button>
        </header>
        <div className="security-center-actions">
          <button type="button" className="btn primary" disabled={starting || status?.running} onClick={() => void start()}>
            {status?.running ? "Scanning…" : starting ? "Starting…" : "Run all scanners"}
          </button>
          <button type="button" className="btn ghost" onClick={() => { setQuarantineOpen((open) => !open); void reloadQuarantine(); }}>
            Protection &amp; quarantine{quarantine.entries.length + quarantine.network_blocks.length ? ` (${quarantine.entries.length + quarantine.network_blocks.length})` : ""}
          </button>
          {status?.started_ms ? (
            <span className="muted small">
              Started {when(status.started_ms)}{status.finished_ms ? ` · finished ${when(status.finished_ms)}` : " · running simultaneously"}
            </span>
          ) : <span className="muted small">No security-center scan has run in this app session.</span>}
        </div>
        {note && <p className="error small" role="alert">{note}</p>}
        {quarantineOpen && (
          <section className="security-quarantine" aria-label="Quarantined security items">
            <header>
              <div><h3>Quarantine</h3><span className="muted small">{quarantine.entries.length} item{quarantine.entries.length === 1 ? "" : "s"} · {bytes(quarantine.total_size)}</span></div>
              <label className="security-select-all">
                <input
                  type="checkbox"
                  checked={quarantine.entries.length > 0 && selected.size === quarantine.entries.length}
                  onChange={(event) => setSelected(event.target.checked ? new Set(quarantine.entries.map((entry) => entry.id)) : new Set())}
                />
                Select all
              </label>
            </header>
            {quarantine.entries.length ? (
              <div className="security-quarantine-list">
                {quarantine.entries.map((entry) => (
                  <label key={entry.id} className="security-quarantine-item">
                    <input
                      type="checkbox"
                      checked={selected.has(entry.id)}
                      onChange={(event) => setSelected((current) => {
                        const next = new Set(current);
                        if (event.target.checked) next.add(entry.id); else next.delete(entry.id);
                        return next;
                      })}
                    />
                    <span>
                      <b>{entry.original_path.split(/[\\/]/).pop() || entry.original_path}</b>
                      <small>{entry.original_path}</small>
                      <small>{entry.action === "startup-disabled" ? "Startup disabled" : "Quarantined"} · {entry.detected_by} · {when(entry.quarantined_ms)} · {bytes(entry.size)}</small>
                      <small>{entry.reason}</small>
                    </span>
                  </label>
                ))}
              </div>
            ) : <p className="muted small">No items are quarantined.</p>}
            <div className="row">
              <button type="button" className="btn ghost" disabled={!selected.size || quarantineBusy || status?.running} onClick={() => void restore()}>
                Restore selected
              </button>
              <button type="button" className="btn danger" disabled={!selected.size || quarantineBusy || status?.running} onClick={() => void permanentlyDelete()}>
                Delete selected permanently
              </button>
            </div>
            <header className="security-network-header">
              <div><h3>Network blocks</h3><span className="muted small">Exact known-miner connections blocked by macOS PF</span></div>
              <label className="security-select-all">
                <input
                  type="checkbox"
                  checked={quarantine.network_blocks.length > 0 && blockedSelected.size === quarantine.network_blocks.length}
                  onChange={(event) => setBlockedSelected(event.target.checked ? new Set(quarantine.network_blocks.map((entry) => entry.id)) : new Set())}
                />
                Select all
              </label>
            </header>
            {quarantine.network_blocks.length ? (
              <div className="security-quarantine-list">
                {quarantine.network_blocks.map((entry) => (
                  <label key={entry.id} className="security-quarantine-item">
                    <input
                      type="checkbox"
                      checked={blockedSelected.has(entry.id)}
                      onChange={(event) => setBlockedSelected((current) => {
                        const next = new Set(current);
                        if (event.target.checked) next.add(entry.id); else next.delete(entry.id);
                        return next;
                      })}
                    />
                    <span>
                      <b>{entry.address}:{entry.port}</b>
                      <small>Blocked {when(entry.created_ms)} · {entry.reason}</small>
                    </span>
                  </label>
                ))}
              </div>
            ) : <p className="muted small">No network endpoints are blocked.</p>}
            <div className="row">
              <button type="button" className="btn ghost" disabled={!blockedSelected.size || quarantineBusy || status?.running} onClick={() => void unblock()}>
                Undo selected blocks
              </button>
            </div>
          </section>
        )}
        <div className="security-scanner-grid">
          {(status?.scanners ?? []).map((scanner) => (
            <ScannerCard key={scanner.id} scanner={scanner} reviewing={reviewing === scanner.id} onReview={(item) => void review(item)} />
          ))}
        </div>
        <p className="muted small security-boundary-note">
          Progress inside a blocking OS read is estimated and capped until that task really finishes. Reports stay on this computer unless you choose an AI review. Temporary administrator access ends with the scan. Restore and permanent deletion open a fresh native authorization prompt; quarantined items stay reversible until you explicitly delete them.
        </p>
      </section>
    </div>
  );
}

/** Settings for background Zero Breach scheduling plus the explicit multi-scanner Security Center. */
export function SecurityScanSettings({ onReview }: { onReview?: (prompt: string) => Promise<void> }) {
  const [status, setStatus] = useState<SecurityScanStatus | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [centerOpen, setCenterOpen] = useState(false);

  const reload = () => api.securityScanStatus().then(setStatus).catch((error) => setNote(String(error)));
  useEffect(() => {
    reload();
    const timer = window.setInterval(reload, 15_000);
    return () => window.clearInterval(timer);
  }, []);

  const save = async (enabled: boolean, intervalHours = status?.interval_hours ?? 168) => {
    setBusy(true);
    try {
      setStatus(await api.securityScanSave({
        enabled,
        interval_hours: intervalHours,
        auto_remove_malicious_extensions: false,
      }));
      setNote("Saved on this computer.");
    } catch (error) {
      setNote(String(error));
    } finally {
      setBusy(false);
    }
  };

  const runWhenIdle = async () => {
    setBusy(true);
    try {
      setStatus(await api.securityScanRun());
      setNote("Scan requested. It will start after five quiet minutes.");
    } catch (error) {
      setNote(String(error));
    } finally {
      setBusy(false);
    }
  };

  if (!status) return <p className="muted small">Checking the local security scanner…</p>;
  return (
    <div className="security-scan-settings">
      <button type="button" className="btn primary security-center-open" onClick={() => setCenterOpen(true)}>
        Check PC Security
      </button>
      <p className="muted small">
        Opens Zero Breach, crypto/bot-network checks and a deeper file/evidence scan together, with separate progress and explanations.
        One native administrator prompt covers the simultaneous scan and automatic reversible quarantine; no standing access is kept.
      </p>
      <label className="toggle">
        <input type="checkbox" checked={status.enabled} disabled={busy} onChange={(event) => void save(event.target.checked)} />
        Run low-priority spyware checks when idle
      </label>
      <label className="msg-field">
        <span>Repeat</span>
        <select value={status.interval_hours} disabled={busy || !status.enabled} onChange={(event) => void save(status.enabled, Number(event.target.value))}>
          <option value={24}>Daily</option>
          <option value={168}>Weekly</option>
          <option value={336}>Every two weeks</option>
          <option value={720}>Monthly</option>
        </select>
      </label>
      <div className="small">
        <b>{!status.installed ? "Scanner not installed" : !status.verified ? "Scanner verification failed" : status.running ? "Scanning" : "Scanner ready"}</b>
        {status.last_summary && <span> · {status.last_summary}</span>}
      </div>
      <div className="muted small">Last completed: {when(status.last_finished_ms)}</div>
      {status.paused_reason && <div className="muted small">{status.paused_reason}</div>}
      {!status.installed && <div className="muted small">Expected approved install: {status.tool_path}</div>}
      {status.last_report && <div className="muted small">Private report: {status.last_report}</div>}
      <div className="row">
        <button type="button" className="btn ghost small-btn" disabled={busy || status.running || !status.verified} onClick={() => void runWhenIdle()}>
          Run when idle
        </button>
        {note && <span className="muted small">{note}</span>}
      </div>
      {centerOpen && <SecurityCenter close={() => setCenterOpen(false)} onReview={onReview} />}
    </div>
  );
}
