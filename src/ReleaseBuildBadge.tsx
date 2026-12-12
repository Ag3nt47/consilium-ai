// A small "Building" emblem for the top bar: a hammer tapping a nail with the release build's
// progress, shown while GitHub is building the installers for a new Consilium version. It reads
// GitHub's public Actions API (no sign-in, nothing identifying is sent), every 10 minutes while
// nothing is building and every 3 minutes while something is, and only while the window is visible.
// That stays well inside GitHub's 60 anonymous requests an hour alongside the update checks.
import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { activeReleaseRun, buildProgress, typicalBuildMs, type BuildProgress, type ReleaseJob, type ReleaseRun } from "./release-build.mjs";
import { expectedRelease, REPO } from "./updates";

const IDLE_POLL_MS = 10 * 60 * 1000;
const ACTIVE_POLL_MS = 3 * 60 * 1000;
const TICK_MS = 15 * 1000;
const TIMEOUT_MS = 15 * 1000;
const API = `https://api.github.com/repos/${REPO}/actions`;

async function getJson(url: string): Promise<unknown> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
  try {
    const res = await fetch(url, { headers: { Accept: "application/vnd.github+json" }, signal: controller.signal });
    if (!res.ok) throw new Error(`GitHub returned HTTP ${res.status}`);
    return await res.json();
  } finally {
    clearTimeout(timer);
  }
}

interface Seen {
  run: ReleaseRun;
  jobs: ReleaseJob[] | null;
  typicalMs: number;
}

/** `onFinished` runs once when a build this badge was showing ends, so the update check can look
 * for the new release straight away instead of at its next scheduled time. */
export function ReleaseBuildBadge({ onFinished }: { onFinished?: () => void }) {
  const [seen, setSeen] = useState<Seen | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const finished = useRef(onFinished);
  finished.current = onFinished;
  const wasBuilding = useRef(false);

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    const poll = async () => {
      window.clearTimeout(timer);
      let building = wasBuilding.current;
      if (document.visibilityState === "visible") {
        try {
          const list = (await getJson(`${API}/workflows/release.yml/runs?branch=main&per_page=20`)) as { workflow_runs?: ReleaseRun[] };
          const runs = Array.isArray(list?.workflow_runs) ? list.workflow_runs : [];
          const run = activeReleaseRun(runs);
          let jobs: ReleaseJob[] | null = null;
          if (run?.id) {
            const answer = (await getJson(`${API}/runs/${run.id}/jobs?per_page=30`).catch(() => null)) as { jobs?: ReleaseJob[] } | null;
            jobs = Array.isArray(answer?.jobs) ? answer.jobs : null;
          }
          if (stopped) return;
          building = !!run;
          setSeen(run ? { run, jobs, typicalMs: typicalBuildMs(runs) } : null);
          setNow(Date.now());
          if (wasBuilding.current && !building) finished.current?.();
          wasBuilding.current = building;
        } catch {
          // Offline or rate-limited: keep what was last seen and try again on schedule.
        }
      }
      if (!stopped) timer = window.setTimeout(poll, building ? ACTIVE_POLL_MS : IDLE_POLL_MS);
    };
    void poll();
    const onShow = () => {
      if (document.visibilityState === "visible") void poll();
    };
    document.addEventListener("visibilitychange", onShow);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onShow);
    };
  }, []);

  // Between GitHub reads the estimate moves on by itself.
  useEffect(() => {
    if (!seen) return;
    const tick = window.setInterval(() => setNow(Date.now()), TICK_MS);
    return () => window.clearInterval(tick);
  }, [seen]);

  const progress: BuildProgress | null = seen ? buildProgress(seen.run, seen.jobs, seen.typicalMs, now) : null;
  if (!seen || !progress) return null;
  const version = expectedRelease();
  const title = `Consilium ${version ? `v${version.replace(/^v/i, "")}` : "update"} is being built on GitHub: ${progress.label}. ` +
    "The percentage is an estimate from how long recent builds took. Click to open the build.";
  const url = seen.run.id ? `https://github.com/${REPO}/actions/runs/${seen.run.id}` : `https://github.com/${REPO}/actions`;
  return (
    <button
      type="button"
      className={`build-badge build-badge-${progress.stage}`}
      onClick={() => void openUrl(url).catch(() => undefined)}
      title={title}
      aria-label={title}
    >
      <svg className="build-badge-icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
        <g className="build-badge-nail">
          <path d="M6.5 13.2h5" className="build-badge-nail-head" />
          <path d="M9 13.2v6.3" />
        </g>
        <path className="build-badge-board" d="M3.5 21h17" />
        <g className="build-badge-hammer">
          <path className="build-badge-handle" d="M13.4 10.6l6.4 6.4" />
          <path className="build-badge-head" d="M9.6 7.3l3.1-3.1 4.6 4.6-3.1 3.1z" />
        </g>
        <g className="build-badge-spark">
          <path d="M5 10.6l-1.3-1.3M9 9.6V8M12.6 10.8l1.2-1.1" />
        </g>
      </svg>
      <span className="build-badge-text">{progress.stage === "publishing" ? "Publishing" : "Building"}</span>
      <span className="build-badge-percent">{progress.percent}%</span>
      <span className="build-badge-meter" aria-hidden="true">
        <span style={{ width: `${progress.percent}%` }} />
      </span>
    </button>
  );
}
