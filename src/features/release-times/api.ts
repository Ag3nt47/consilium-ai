import { command } from "../backend";
import type { GitHubRun, Release, Update } from "./timing.mjs";

const BEGAN = Date.parse("2026-01-10T08:00:00Z"), MINUTE = 60_000, time = (minutes: number) => new Date(BEGAN + minutes * MINUTE).toISOString();
// Invented, and the same every time.
const demoUpdates: Update[] = [
  { version: "1.4.1", from: "1.4.0", os: "linux", began: BEGAN + 66 * MINUTE, loaded: BEGAN + 66.6 * MINUTE, staged: BEGAN + 66.7 * MINUTE, installing: BEGAN + 81 * MINUTE, running: BEGAN + 81.3 * MINUTE, bytes: 98_400_000, failed: false },
  { version: "1.4.0", from: "1.3.9", os: "linux", began: BEGAN - 3_000 * MINUTE, loaded: null, staged: null, installing: null, running: null, bytes: null, failed: true },
];
const job = (name: string, runner: string, from: number, took: number, save: number): GitHubRun["jobs"][number] => ({
  name, result: "success", runner, asked: time(from - 0.1), began: time(from), ended: time(from + took),
  steps: [{ name: "Run tauri-apps/tauri-action@v0", began: time(from + 2), ended: time(from + took - save) }, { name: "Post Run Swatinem/rust-cache@v2", began: time(from + took - save), ended: time(from + took) }],
});
function checkedDemo(): GitHubRun {
  const sample = demoRun(2, 0, 47, 0.02);
  const mac = sample.jobs[1];
  mac.runner = "macos-26";
  mac.steps?.push({ name: "Verify universal macOS installer on Apple silicon", began: time(47), ended: time(47.5) });
  const intel = job("verify-intel", "macos-26-intel", 49, 2, 0);
  intel.steps = [{ name: "Verify universal macOS installer on Intel", began: time(50), ended: time(50.5) }];
  sample.jobs.splice(-1, 1, intel, job("publish", "ubuntu-latest", 51.2, 0.1, 0));
  sample.ended = time(51.4);
  return sample;
}
const demoRun = (id: number, start: number, mac: number, save: number): GitHubRun => ({
  id, sha: `demo${id}`, attempt: 1, created: time(start), ended: time(start + mac + 2), jobs: [
    job("prepare", "ubuntu-latest", start + 0.2, 0.3, 0), job("build (macos)", "macos-intel", start + 1, mac, save), job("build (windows)", "windows-latest", start + 1, 14, 0.02), job("build (ubuntu)", "ubuntu-22.04", start + 1, 9, 0.02),
    job("publish", "ubuntu-latest", start + mac + 1.2, 0.1, 0)],
});

export interface GitHubTimes { runs: GitHubRun[]; releases: Release[] }
export const updatesView = command<object, Update[]>("release_times_view", () => demoUpdates);
export const githubTimes = command<object, GitHubTimes>("release_times_github", () => ({
  runs: [checkedDemo(), demoRun(1, -3_100, 71, 1.6)],
  releases: [{ version: "1.4.1", published: time(51.4), sha: "demo2" }, { version: "1.4.0", published: time(-3_028), sha: "demo1" }],
}));
