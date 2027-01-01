import { useId, useRef, useState } from "react";
import { api, IN_APP, type ModelFolderReport, type AgentInfo, type ScoutCandidate, type ScoutReport } from "./api";
import { blueModel } from "./blue-models.mjs";
import { hiveCapacity } from "./hive-fit.mjs";
import { wrappedFocusIndex } from "./feature-request.mjs";
import { later } from "./later";
import { isLocalOffline } from "./localpower";

const LocalWorkLog = later(() => import("./LocalWorkLog").then((module) => module.LocalWorkLog));

const FIT_LABEL: Record<ScoutCandidate["fit"], string> = {
  comfortable: "Fits well",
  tight: "Fits, tight",
  too_big: "Too big",
  not_for_chat: "Not for chat",
};

const gigabytes = (mb: number) => `${(mb / 1024).toFixed(1)} GB`;

/** GGUF files are memory estimates only. They never enter the runnable Ollama list. */
function ModelFolderScout() {
  const [report, setReport] = useState<ModelFolderReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const memory = (mb: number) => mb > 0 && mb < 102.4 ? "<0.1 GiB" : `${(mb / 1024).toFixed(1)} GiB`;

  async function choose() {
    if (busy) return;
    setBusy(true);
    setReport(null);
    setMessage("");
    try {
      const result = await api.scoutModelFolder();
      if (result) setReport(result);
      else setMessage("No folder selected.");
    } catch {
      setMessage("Could not scan this folder. Choose a readable folder on a supported local drive without links.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="local-ai-scout" aria-label="LM Studio and llama.cpp model files">
      <div className="local-ai-scout-head">
        <strong>LM Studio and llama.cpp</strong>
        <button type="button" className="btn ghost small-btn" aria-disabled={busy} onClick={() => void choose()}>
          {busy ? "Checking…" : IN_APP ? "Choose model folder" : "Show sample folder"}
        </button>
      </div>
      <p className="muted small">
        Estimate memory from GGUF sizes and headers, up to three folders deep. The scan stays here and does not start a model or change your favorite.
      </p>
      {message && <p role="status" className="small">{message}</p>}
      {report && (
        <>
          <div className="small" role="status">
            {report.models.length ? `Model estimates in order of size (${report.models.length}).` : "No supported GGUF models found."}{" "}
            {report.budget_mb === null ? "RAM could not be measured." : `RAM budget after system reserve is ${memory(report.budget_mb)}.`}{" "}
            {report.limited && "Partial scan. Choose a smaller folder to check more files. "}
            {report.incomplete_sets > 0 && `Incomplete or conflicting shard sets skipped (${report.incomplete_sets}). `}
            {report.skipped > 0 && `Other files or folders skipped (${report.skipped}).`}
          </div>
          {report.models.length > 0 && (
            <ol className="local-ai-scout-list" tabIndex={0} aria-label="GGUF memory estimates">
              {report.models.map((model, i) => (
                <li className={`local-ai-scout-row fit-${model.fit ?? "unknown"}`} key={i}>
                  <span className="local-ai-scout-name">
                    <bdi>{model.name}</bdi>
                    <small className="local-ai-scout-fit">{model.fit ? FIT_LABEL[model.fit] : "Fit unknown"}</small>
                  </span>
                  <small className="muted local-ai-scout-why">
                    {model.files === 1 ? "1 file" : `${model.files} shards`} · {memory(model.size_mb)} on disk · about {memory(model.needs_mb)} to run
                  </small>
                </li>
              ))}
            </ol>
          )}
          <p className="muted small">
            System RAM only. Actual memory depends on context and GPU use. File integrity, chat support and runner compatibility are unverified.
          </p>
          <button type="button" className="link" onClick={() => setReport(null)}>Clear folder results</button>
        </>
      )}
    </section>
  );
}

const RAM_RESERVE_OPTIONS = [
  { mb: 768, label: "0.8 GB (default)" },
  { mb: 1536, label: "1.5 GB" },
  { mb: 2048, label: "2.0 GB" },
  { mb: 3072, label: "3.0 GB" },
  { mb: 4096, label: "4.0 GB" },
  { mb: 6144, label: "6.0 GB" },
  { mb: 8192, label: "8.0 GB" },
];

const CLOUD_THRESHOLD_OPTIONS = [
  { percent: 0, label: "Only when all cloud AIs are out" },
  { percent: 10, label: "When cloud usage is at or below 10%" },
  { percent: 20, label: "When cloud usage is at or below 20%" },
  { percent: 30, label: "When cloud usage is at or below 30%" },
  { percent: 50, label: "When cloud usage is at or below 50%" },
];

export interface LocalAiBackupOptions {
  autoBackup?: boolean;
  minFreeRamMb?: number;
  cloudBelowPercent?: number;
}

export function LocalAiPreferences({
  agents,
  favorite,
  order,
  customOrder,
  autoBackup,
  minFreeRamMb,
  cloudBelowPercent,
  onSave,
  onScout,
  onMove,
  archiveError,
  onAdopt,
  onPractice,
  onPracticeReport,
  onClose,
}: {
  agents: AgentInfo[];
  favorite: string | null;
  order: string[];
  customOrder: boolean;
  autoBackup: boolean;
  minFreeRamMb: number;
  cloudBelowPercent: number;
  onSave: (favorite: string | null, order: string[], options?: LocalAiBackupOptions) => Promise<void>;
  /** Ranks the models installed on this computer, including those not in the council. */
  onScout: () => Promise<ScoutReport>;
  onMove: (model: string, after: () => void) => Promise<void>;
  archiveError: string;
  /** Makes an installed model the favourite, adding it to the council if needed. */
  onAdopt: (model: string) => Promise<void>;
  /** Starts a practice run for this local AI in a new conversation and opens it. */
  onPractice: (agent: AgentInfo) => Promise<void>;
  /** How the last practice run went, in plain words. */
  onPracticeReport: () => Promise<string>;
  onClose: () => void;
}) {
  const title = useId();
  const dialog = useRef<HTMLDivElement>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [scouting, setScouting] = useState(false);
  const [report, setReport] = useState<ScoutReport | null>(null);
  const [splitMb, setSplitMb] = useState(0);
  const ids = agents.map((agent) => agent.id);
  const [practising, setPractising] = useState(false);
  const [practiceResult, setPracticeResult] = useState("");
  // The work log is a wider window of its own; it takes this one's place while it is open.
  const [showWorkLog, setShowWorkLog] = useState(false);
  // The favourite is the one that takes over, so it is the one worth trying; else the first backup.
  const practiceAgent = agents.find((agent) => agent.id === favorite) ?? agents[0] ?? null;

  async function practise() {
    if (!practiceAgent || practising || saving) return;
    setPractising(true);
    setError("");
    try {
      await onPractice(practiceAgent);
    } catch (error) {
      setError(`Couldn't start the practice run: ${error}`);
      setPractising(false);
    }
  }

  async function showPracticeResult() {
    if (practising) return;
    setError("");
    try {
      setPracticeResult(await onPracticeReport());
    } catch (error) {
      setPracticeResult("");
      setError(`${error}`);
    }
  }

  async function scanModels() {
    const next = await onScout();
    const candidates = next.candidates.filter((item) => !blueModel(item.model));
    setSplitMb(candidates.some((item) => item.fit === "too_big") ? await hiveCapacity(api, next.machine) : 0);
    setReport({ ...next, candidates });
  }

  async function chooseArchive(model: string) {
    if (saving || scouting) return;
    setError("");
    try {
      await onMove(model, () => void scout());
    } catch (e) {
      setError(String(e));
    }
  }

  async function scout() {
    if (scouting || saving) return;
    setScouting(true);
    setError("");
    try {
      await scanModels();
    } catch (error) {
      setReport(null);
      setError(`Couldn't scan this computer's models: ${error}`);
    } finally {
      setScouting(false);
    }
  }

  async function adopt(model: string) {
    if (saving || scouting) return;
    setSaving(true);
    setError("");
    try {
      await onAdopt(model);
      await scanModels();
    } catch (error) {
      setError(`Couldn't make ${model} the favorite: ${error}`);
    } finally {
      setSaving(false);
    }
  }

  async function save(nextFavorite: string | null, nextOrder: string[], options?: LocalAiBackupOptions) {
    if (saving) return;
    const focused = document.activeElement;
    setSaving(true);
    setError("");
    try {
      await onSave(nextFavorite, nextOrder, options);
    } catch (error) {
      setError(`Couldn't save local AI preferences: ${error}`);
    } finally {
      setSaving(false);
      // Moving a keyed row can blur its focused button. Keep keyboard navigation in the dialog.
      if (focused instanceof HTMLElement) {
        requestAnimationFrame(() => {
          if (document.activeElement === document.body && dialog.current?.contains(focused)) {
            focused.focus();
          }
        });
      }
    }
  }

  function move(index: number, to: number) {
    const firstFallback = favorite && ids[0] === favorite ? 1 : 0;
    if (index < firstFallback || to < firstFallback || to >= ids.length) return;
    const next = ids.slice();
    const [id] = next.splice(index, 1);
    next.splice(to, 0, id);
    void save(favorite, next);
  }

  function close() {
    if (!saving) onClose();
  }

  if (showWorkLog) return <LocalWorkLog onClose={() => setShowWorkLog(false)} />;

  return (
    <div className="modal-backdrop" onClick={close}>
      <div
        ref={dialog}
        className="modal local-ai-preferences"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-busy={saving}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            close();
          }
          if (event.key !== "Tab") return;
          const focusable = Array.from(
            event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), select:not(:disabled), [tabindex='0']"),
          );
          const next = wrappedFocusIndex(focusable.indexOf(document.activeElement as HTMLElement), focusable.length, event.shiftKey);
          if (next >= 0) {
            event.preventDefault();
            focusable[next].focus();
          }
        }}
      >
        <h2 id={title}>Local AIs</h2>
        <p className="muted small">
          Available local AIs are tried in backup order. Your favorite always stays first and carries a gold star on its Council box: it is started first when the cloud AIs run out or a local AI is called for. Reorder the remaining backups.
        </p>
        {agents.length ? (
          <ol className="local-ai-order" role="list" aria-label="Local AI backup order">
            {agents.map((agent, index) => {
              const starred = favorite === agent.id;
              return (
                <li key={agent.id} className="local-ai-order-row">
                  <span className="local-ai-rank">
                    <span className="visually-hidden">Backup position </span>{index + 1}
                  </span>
                  <span className="local-ai-order-name">
                    <strong>{agent.name}</strong>
                    {isLocalOffline(agent) && <small className="muted">{agent.local_power === "starting" ? "Starting" : "Off"}</small>}
                  </span>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action local-ai-star"
                    aria-pressed={starred}
                    aria-disabled={saving}
                    aria-label={`Favorite ${agent.name}`}
                    title={starred ? `Clear ${agent.name} as favorite` : `Make ${agent.name} your favorite`}
                    onClick={() => void save(starred ? null : agent.id, order)}
                  >
                    <span aria-hidden="true">{starred ? "\u2605" : "\u2606"}</span>
                  </button>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action"
                    aria-disabled={saving || index === 0 || (favorite === ids[0] && index === 1)}
                    aria-label={`Move ${agent.name} up`}
                    title={`Move ${agent.name} up`}
                    onClick={() => move(index, index - 1)}
                  >
                    <span aria-hidden="true">↑</span>
                  </button>
                  <button
                    type="button"
                    className="btn ghost local-ai-order-action"
                    aria-disabled={saving || starred || index === agents.length - 1}
                    aria-label={`Move ${agent.name} down`}
                    title={`Move ${agent.name} down`}
                    onClick={() => move(index, index + 1)}
                  >
                    <span aria-hidden="true">↓</span>
                  </button>
                </li>
              );
            })}
          </ol>
        ) : (
          <p className="muted small">Add a local AI to the Council to set its backup position.</p>
        )}
        <div className="local-ai-scout">
          <div className="local-ai-scout-head">
            <strong>Automatic backup</strong>
          </div>
          <label className="local-ai-backup-toggle">
            <input
              type="checkbox"
              checked={autoBackup}
              disabled={saving}
              onChange={(event) => void save(favorite, order, { autoBackup: event.target.checked })}
            />
            <span>Start ranked local AIs automatically when cloud AIs cannot answer</span>
          </label>
          <div className="local-ai-backup-fields">
            <label className="local-ai-backup-field">
              <span>Minimum free RAM to keep</span>
              <select
                value={minFreeRamMb}
                disabled={saving || !autoBackup}
                onChange={(event) => void save(favorite, order, { minFreeRamMb: Number(event.target.value) })}
              >
                {!RAM_RESERVE_OPTIONS.some((option) => option.mb === minFreeRamMb) && (
                  <option value={minFreeRamMb}>{gigabytes(minFreeRamMb)} (custom)</option>
                )}
                {RAM_RESERVE_OPTIONS.map((option) => (
                  <option key={option.mb} value={option.mb}>{option.label}</option>
                ))}
              </select>
            </label>
            <label className="local-ai-backup-field">
              <span>Cloud availability trigger</span>
              <select
                value={cloudBelowPercent}
                disabled={saving || !autoBackup}
                onChange={(event) => void save(favorite, order, { cloudBelowPercent: Number(event.target.value) })}
              >
                {!CLOUD_THRESHOLD_OPTIONS.some((option) => option.percent === cloudBelowPercent) && (
                  <option value={cloudBelowPercent}>When cloud usage is at or below {cloudBelowPercent}%</option>
                )}
                {CLOUD_THRESHOLD_OPTIONS.map((option) => (
                  <option key={option.percent} value={option.percent}>{option.label}</option>
                ))}
              </select>
            </label>
          </div>
          <p className="muted small">
            {autoBackup
              ? "A backup model only starts automatically if the computer still keeps at least this much free memory on top of its weights."
              : "Automatic backup is off. Manual Turn On, Turn On All, and Practice Run still use your favorite and order above."}
          </p>
        </div>
        <div className="local-ai-scout">
          <div className="local-ai-scout-head">
            <strong>Model fit and storage</strong>
            <button type="button" className="btn ghost small-btn" aria-disabled={scouting || saving} onClick={() => void scout()}>
              {scouting ? "Scanning…" : report ? "Scan again" : "Scan installed models"}
            </button>
          </div>
          {!report && !scouting && (
            <p className="muted small">
              Checks every model Ollama has on this computer, including ones never added to the Council, against its memory and processor.
            </p>
          )}
          {archiveError && <p className="error small" role="alert">{archiveError}</p>}
          {report && (
            <>
              <p className="small" role="status">{report.summary}</p>
              {report.candidates.length > 0 && (
                <ol className="local-ai-scout-list" role="list" aria-label="Installed models, best first">
                  {report.candidates.map((candidate) => {
                    const usable = candidate.fit === "comfortable" || candidate.fit === "tight";
                    const split = candidate.fit === "too_big" && candidate.size_mb > 0 && candidate.size_mb <= splitMb;
                    const isFavorite = candidate.agent !== null && candidate.agent === favorite;
                    return (
                      <li key={candidate.model} className={`local-ai-scout-row fit-${candidate.fit}${candidate.model === report.best ? " is-best" : ""}`}>
                        <span className="local-ai-scout-name">
                          <strong>{candidate.model}</strong>
                          <small className="local-ai-scout-fit">{split ? "Possible hive split" : FIT_LABEL[candidate.fit]}</small>
                          {candidate.model === report.best && <small className="local-ai-scout-best">Best fit</small>}
                          {usable && !candidate.in_council && <small className="muted">Not in the Council</small>}
                        </span>
                        <small className="muted local-ai-scout-why" title={`File ${gigabytes(candidate.size_mb)}; needs about ${gigabytes(candidate.needs_mb)}`}>{candidate.why}</small>
                        <div className="local-ai-scout-actions">
                          {usable && (
                            isFavorite ? (
                              <span className="local-ai-scout-current"><span className="agent-favorite-star" aria-hidden="true">{"\u2605"}</span> Favorite</span>
                            ) : (
                              <button
                                type="button"
                                className="btn ghost small-btn"
                                aria-disabled={saving || scouting}
                                title={candidate.in_council ? `Make ${candidate.model} the favorite` : `Add ${candidate.model} to the Council and make it the favorite`}
                                onClick={() => void adopt(candidate.model)}
                              >
                                {candidate.in_council ? "Make favorite" : "Add as favorite"}
                              </button>
                            )
                          )}
                          {candidate.size_mb >= 50 && <button type="button" className="link"
                            disabled={saving || scouting}
                            aria-label={`Move ${candidate.model} to another drive`}
                            onClick={() => void chooseArchive(candidate.model)}>Move to drive…</button>}
                        </div>
                        {split && <small className="local-ai-split">Linked computers report enough combined memory for the weights. Verify the split in Model fit before moving.</small>}
                      </li>
                    );
                  })}
                </ol>
              )}
              <p className="muted small">Turn off a model before moving it. Choose a folder on a second drive. The Council keeps a card to restore it. Moving frees disk space only.</p>
              <p className="muted small">
                An estimate from each model's size against {gigabytes(report.machine.total_memory_mb)} of memory and {report.machine.cores} processor cores.{" "}
                {report.machine.gpu_memory_mb
                  ? `The estimate counts ${gigabytes(report.machine.gpu_memory_mb)} of graphics memory. Check that your model runtime supports the hardware.`
                  : report.machine.gpu_shared
                    ? "This Mac's graphics chip shares that memory and was counted."
                    : "No dedicated graphics memory was counted. The scout checks NVIDIA cards on every system. On Linux and Windows it also checks AMD and Intel cards when their drivers report dedicated memory."}
              </p>
            </>
          )}
        </div>
        <ModelFolderScout />
        <div className="local-ai-scout">
          <div className="local-ai-scout-head">
            <strong>Practice run</strong>
            <span className="row">
              <button type="button" className="btn ghost small-btn" aria-disabled={practising} onClick={() => void showPracticeResult()}>
                Show the last result
              </button>
              <button type="button" className="btn ghost small-btn" aria-disabled={!practiceAgent || practising || saving} onClick={() => void practise()}>
                {practising ? "Starting…" : practiceAgent ? `Try ${practiceAgent.name}` : "Try a local AI"}
              </button>
            </span>
          </div>
          <p className="muted small">
            Gives {practiceAgent ? practiceAgent.name : "a local AI"} one small real task in a new conversation: correct a wrong total in a three-line file, in a
            practice folder inside Consilium's own data folder. Auto-run is switched on in that conversation, so its commands run by themselves there, and the
            other AIs are switched off in it. Come back here for the result when it stops.
          </p>
          {practiceResult && <pre className="small local-ai-practice-result" role="status">{practiceResult}</pre>}
        </div>
        <div className="local-ai-scout">
          <div className="local-ai-scout-head">
            <strong>Work log</strong>
            <button type="button" className="btn ghost small-btn" aria-haspopup="dialog" aria-disabled={saving} onClick={() => { if (!saving) setShowWorkLog(true); }}>
              Show the work log
            </button>
          </div>
          <p className="muted small">
            What each local AI was asked, how long it took, what it was thinking when its model says, and what Consilium sent back or held: one line for
            each turn, with a summary for each model. Kept on this computer only.
          </p>
        </div>
        {error && <p className="error small" role="alert">{error}</p>}
        {saving && <span className="visually-hidden" role="status">Saving local AI preferences…</span>}
        <div className="row end">
          {(customOrder || agents.length > 1) && (
            <button
              type="button"
              className="btn ghost"
              aria-disabled={saving}
              onClick={() => void save(favorite, customOrder ? [] : ids)}
            >
              {customOrder ? "Use default order" : "Use this order"}
            </button>
          )}
          <button type="button" autoFocus className="btn primary" aria-disabled={saving} onClick={close}>Done</button>
        </div>
      </div>
    </div>
  );
}
