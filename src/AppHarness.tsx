import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { appHarness } from "./council-harnesses";
import { CatalogPilot, type PilotMenu } from "./PilotPicker";
import {
  SHOWS, doorAbout, doorLabel, filterAdapters, guidanceWords, lookedWords, sortAdapters, sourceLabel, stateLabel, summaryWords,
  triedMark, triedWords, versionWords, type HarnessAdapter, type HarnessShow, type HarnessView,
} from "./app-harness.mjs";
import "./app-harness.css";

/** Everything one adapter says: what the app can do, how it is handed a script, and the cautions. */
function AdapterFacts({ adapter }: { adapter: HarnessAdapter }) {
  return (
    <dl className="app-harness-facts">
      <dt>Can do</dt>
      <dd>{adapter.can.join("; ")}</dd>
      <dt>Command form</dt>
      <dd>
        {adapter.command ? <code>{adapter.command}</code> : "None: this app is described only."}
        <div className="muted">{adapter.script}</div>
      </dd>
      <dt>Result</dt>
      <dd>{adapter.result}</dd>
      <dt>Before approving</dt>
      <dd>
        {adapter.cautions.length ? (
          <ul>{adapter.cautions.map((caution) => <li key={caution}>{caution}</li>)}</ul>
        ) : (
          "The adapter gives no caution."
        )}
      </dd>
      <dt>Tried</dt>
      <dd>{triedWords(adapter)}</dd>
      {adapter.unverified && (
        <>
          <dt>Unverified</dt>
          <dd className="app-harness-unverified">{adapter.unverified}</dd>
        </>
      )}
    </dl>
  );
}

/**
 * Settings → Tools → App harness: the creative and game apps the AIs can drive on this computer.
 * Each app has an adapter, which only describes it. This list shows what was found; it starts
 * no app and runs no script. An AI's script still goes through a command box the person approves.
 */
export default function AppHarness({ pilots }: { pilots: PilotMenu }) {
  const [view, setView] = useState<HarnessView>();
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState("");
  const [show, setShow] = useState<HarnessShow>("all");

  const load = useCallback(async (again: boolean) => {
    setBusy(true);
    setError("");
    try {
      setView(await (again ? api.refreshAppHarness() : api.appHarness()));
    } catch (failure) {
      setError(`Couldn't look for apps: ${failure}`);
    } finally {
      setBusy(false);
    }
  }, []);
  useEffect(() => { void load(false); }, [load]);

  async function openFolder() {
    setError("");
    try {
      await api.openAppHarnessFolder();
    } catch (failure) {
      setError(`Couldn't open the adapters folder: ${failure}`);
    }
  }

  const shown = filterAdapters(sortAdapters(view?.adapters ?? []), { show });

  return (
    <details className="small app-harness">
      <summary>App harness</summary>
      <p className="muted small">
        Apps the AIs can drive on this computer, such as Blender, ffmpeg, Unreal Engine, FreeCAD, GIMP and Inkscape. Each has an
        adapter: a small description of how to find the app, what it can do, the command that hands it a script, how the result
        comes back and what to know before approving. An adapter runs nothing by itself. An AI writes its script to a file in the
        project folder and puts the command in a command box, which you approve like any other. Consilium only looks for the apps,
        and asks a built-in app its version; it never starts a program that one of your own adapter files names.
      </p>
      <div className="row app-harness-bar">
        <button type="button" className="btn small-btn" disabled={busy} title="Read the adapters folder and look for every app again" onClick={() => void load(true)}>
          {busy ? "Looking…" : "Refresh"}
        </button>
        <button type="button" className="btn ghost small-btn" title="Open the folder your own adapter files go in" onClick={() => void openFolder()}>
          Open the adapters folder
        </button>
        <label className="muted small">
          Show{" "}
          <select value={show} onChange={(event) => setShow(event.target.value as HarnessShow)}>
            {SHOWS.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}
          </select>
        </label>
      </div>
      {error && <p role="alert">{error}</p>}
      {pilots.error && <p role="alert">{pilots.error}</p>}
      {view === undefined ? (
        !error && <p className="muted small" role="status">Looking for apps…</p>
      ) : (
        <>
          <p className="muted small" role="status">{summaryWords(view)} {lookedWords(view.scanned_at)}</p>
          {shown.length === 0 ? (
            <p className="muted small">No app matches this choice.</p>
          ) : (
            <ul className="tool-list">
              {shown.map((adapter) => {
                const mark = triedMark(adapter);
                const version = versionWords(adapter);
                return (
                  <li key={`${adapter.source}:${adapter.id}`}>
                    <div className="tool-head">
                      <b>{adapter.name}</b>
                      {mark && <span className="tool-state app-harness-mark" title={adapter.unverified ?? triedWords(adapter)}>{mark}</span>}
                      <span className={`tool-state ${adapter.found ? "on" : ""}`}>{stateLabel(adapter)}</span>
                    </div>
                    <div className="muted small">
                      {sourceLabel(adapter.source)} · <span title={doorAbout(adapter.door)}>{doorLabel(adapter.door)}</span>
                      {version && ` · ${version}`}
                    </div>
                    {adapter.found && <div className="muted small"><code>{adapter.found}</code></div>}
                    <CatalogPilot menu={pilots} harness={appHarness(adapter)} />
                    <details className="app-harness-more">
                      <summary>What it can do and how it is run</summary>
                      <AdapterFacts adapter={adapter} />
                    </details>
                  </li>
                );
              })}
            </ul>
          )}
          {view.refused.length > 0 && (
            <>
              <div className="section-label">Refused adapter files</div>
              <p className="muted small">These files in your adapters folder were not accepted. They are not shown to any AI. Fix the file and press Refresh.</p>
              <ul className="tool-list">
                {view.refused.map((refused) => (
                  <li key={refused.file}>
                    <div className="tool-head">
                      <b><code>{refused.file}</code></b>
                      <span className="tool-state app-harness-mark">Refused</span>
                    </div>
                    <div className="muted small">{refused.reason}</div>
                  </li>
                ))}
              </ul>
            </>
          )}
          <details className="app-harness-more">
            <summary>What the AIs are told</summary>
            <p className="muted small">
              An AI that works in a project folder gets exactly this, and only while at least one app is found. The format of an
              adapter file is in <code>docs/APP_HARNESS.md</code>; yours go in <code>{view.folder}</code>.
            </p>
            <pre className="app-harness-guidance">{guidanceWords(view)}</pre>
          </details>
        </>
      )}
    </details>
  );
}
