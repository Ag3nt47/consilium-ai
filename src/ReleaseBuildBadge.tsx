// A small "Building" emblem for the top bar: a hammer tapping a nail with the release build's
// progress, shown while GitHub is building the installers for a new Consilium version. It reads
// GitHub's public Actions API (no sign-in, nothing identifying is sent), every 10 minutes while
// nothing is building and every 3 minutes while something is, and only while the window is visible.
// That stays well inside GitHub's 60 anonymous requests an hour alongside the update checks.
import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { noticeBoard } from "./progress-notices.mjs";
import { activeReleaseRun, buildProgress, buildTimeLeftMs, installerJobs, typicalBuildMs, type BuildProgress, type ReleaseJob, type ReleaseRun } from "./release-build.mjs";
import { expectedRelease, REPO } from "./updates";

const IDLE_POLL_MS = 10 * 60 * 1000;
const ACTIVE_POLL_MS = 3 * 60 * 1000;
const TICK_MS = 15 * 1000;
const MIN_GAP_MS = 60 * 1000;
const TIMEOUT_MS = 15 * 1000;
const API = `https://api.github.com/repos/${REPO}/actions`;
const NOTICE_ID = "release-build";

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

/** `onFinished` runs once when a build this badge was showing ends well, so the update check can
 * look for the new release straight away instead of at its next scheduled time. A build that ends
 * badly stays on screen as "Failed" (linking to the run) until a newer release run replaces it. */
export function ReleaseBuildBadge({ onFinished }: { onFinished?: () => void }) {
  const [seen, setSeen] = useState<Seen | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const finished = useRef(onFinished);
  finished.current = onFinished;
  const shown = useRef<Seen | null>(null);

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    let inFlight = false;
    let lastStart = 0;
    const show = (next: Seen | null) => {
      shown.current = next;
      setSeen(next);
      setNow(Date.now());
    };
    const jobsOf = async (id: number) => {
      const answer = (await getJson(`${API}/runs/${id}/jobs?per_page=30`).catch(() => null)) as { jobs?: ReleaseJob[] } | null;
      return Array.isArray(answer?.jobs) ? answer.jobs : null;
    };
    const poll = async (force: boolean) => {
      // One read at a time, and visibility flips (lock/unlock, tab switches) can't trigger reads
      // closer together than MIN_GAP_MS: the anonymous API allows only 60 requests an hour.
      if (inFlight || (!force && Date.now() - lastStart < MIN_GAP_MS)) return;
      window.clearTimeout(timer);
      inFlight = true;
      lastStart = Date.now();
      try {
        if (document.visibilityState === "visible") {
          const list = (await getJson(`${API}/workflows/release.yml/runs?branch=main&per_page=20`)) as { workflow_runs?: ReleaseRun[] };
          const runs = Array.isArray(list?.workflow_runs) ? list.workflow_runs : [];
          const typicalMs = typicalBuildMs(runs);
          const run = activeReleaseRun(runs);
          const previous = shown.current;
          if (run?.id) {
            const jobs = await jobsOf(run.id);
            if (!stopped) show({ run, jobs, typicalMs });
          } else if (previous?.run.id) {
            const ended = runs.find((r) => r.id === previous.run.id);
            const newer = runs.some((r) => (r.id ?? 0) > (previous.run.id ?? 0) && r.status === "completed" && r.conclusion === "success");
            if (newer || !ended) {
              if (!stopped) show(null);
            } else if (ended.status === "completed" && previous.run.status !== "completed") {
              if (ended.conclusion === "success" || ended.conclusion === "skipped") {
                if (!stopped) show(null);
                finished.current?.();
              } else {
                const jobs = await jobsOf(ended.id!);
                if (!stopped) show({ run: ended, jobs: jobs ?? previous.jobs, typicalMs });
              }
            }
          }
        }
      } catch {
        // Offline or rate-limited: keep what was last seen and try again on schedule.
      } finally {
        inFlight = false;
        const active = shown.current && shown.current.run.status !== "completed";
        if (!stopped) timer = window.setTimeout(() => void poll(true), active ? ACTIVE_POLL_MS : IDLE_POLL_MS);
      }
    };
    void poll(true);
    const onShow = () => {
      if (document.visibilityState === "visible") void poll(false);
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
    if (!seen || seen.run.status === "completed") return;
    const tick = window.setInterval(() => setNow(Date.now()), TICK_MS);
    return () => window.clearInterval(tick);
  }, [seen]);

  const progress: BuildProgress | null = seen ? buildProgress(seen.run, seen.jobs, seen.typicalMs, now) : null;
  const version = expectedRelease();
  const name = `Consilium ${version ? `v${version.replace(/^v/i, "")}` : "update"}`;

  // The same build as a progress notice, with the time left as a number that counts down. It is
  // posted when what it says changes, not on every tick, so a finished or failed build leaves
  // the notices after a few seconds while this emblem stays.
  const runId = seen?.run.id;
  const percent = progress?.percent;
  const stage = progress?.stage;
  const complete = percent === 100;
  const leftMinutes = seen && progress && stage !== "failed" && !complete
    ? Math.ceil((buildTimeLeftMs(seen.run, seen.typicalMs, now) ?? 0) / 60_000) || null
    : null;
  const installers = seen ? installerJobs(seen.jobs) : null;
  const built = installers ? `${installers.done} of ${installers.total} installers built` : "";
  useEffect(() => {
    if (percent === undefined || stage === undefined) {
      noticeBoard.clear(NOTICE_ID);
      return;
    }
    noticeBoard.post({
      id: NOTICE_ID,
      label: `Building ${name}`,
      source: "GitHub",
      percent,
      leftMs: leftMinutes === null ? null : leftMinutes * 60_000,
      state: stage === "failed" ? "failed" : complete ? "done" : "running",
      detail: stage === "publishing" ? "Publishing the release" : built,
      href: runId ? `https://github.com/${REPO}/actions/runs/${runId}` : `https://github.com/${REPO}/actions`,
    });
  }, [percent, stage, complete, leftMinutes, built, name, runId]);
  useEffect(() => () => noticeBoard.clear(NOTICE_ID), []);

  if (!seen || !progress) return null;
  const title = progress.stage === "failed"
    ? `${name} release build failed on GitHub: ${progress.label}. Click to open the run.`
    : `${name} is being built on GitHub: ${progress.label}. Click to open the build.`;
  const url = seen.run.id ? `https://github.com/${REPO}/actions/runs/${seen.run.id}` : `https://github.com/${REPO}/actions`;
  const word = progress.stage === "failed" ? "Failed" : progress.stage === "publishing" ? "Publishing" : "Building";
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
      <span className="build-badge-text">{word}</span>
      <span className="build-badge-percent">{progress.percent}%</span>
      <span className="build-badge-meter" aria-hidden="true">
        <span style={{ width: `${progress.percent}%` }} />
      </span>
    </button>
  );
}
