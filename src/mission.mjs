// How a mission (src-tauri/src/mission.rs) reads in the window.

/** Conditions as typed, one a line. Bullets and numbers people put in front are dropped. */
export const conditionsOf = (text) =>
  text.split(/\r?\n/).map((line) => line.replace(/^\s*(?:[-*•]|\d+[.)])\s+/, "").trim()).filter(Boolean).slice(0, 12);

/** Where a mission stands, in a few words. `waiting` counts what waits for the person in its chat. */
export function missionStatus(mission, { busy = false, waiting = 0 } = {}) {
  switch (mission.state) {
    case "finished": return { tone: "good", text: "Finished" };
    case "gaps": return { tone: "warn", text: "Ended with something missing" };
    case "stopped": return { tone: "muted", text: "Stopped" };
    default:
      if (waiting) return { tone: "warn", text: `Needs you: ${waiting} waiting` };
      return busy ? { tone: "live", text: "Working" } : { tone: "muted", text: "Paused: nobody is answering now" };
  }
}

export function proofText(proof) {
  switch (proof.kind) {
    case "command": return { mark: "✓", tone: "good", text: `Proved: ${proof.command} succeeded here` };
    case "file": return { mark: "✓", tone: "good", text: `Proved: ${proof.path} is there${proof.changed ? ", made or changed by this mission" : ""}` };
    case "stated": return { mark: "?", tone: "warn", text: `Not checked, the AI says: ${proof.text}` };
    default: return { mark: "✗", tone: "bad", text: `Not shown: ${proof.why}` };
  }
}

export function tookText(ms) {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return "under a minute";
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

const files = (n) => `${n} ${n === 1 ? "file" : "files"}`;

/** What Undo will do, said before it is done. */
export function undoQuestion(report) {
  const commits = report.commits?.length
    ? ` Its ${report.commits.length === 1 ? "commit stays" : `${report.commits.length} commits stay`} in the Git history.` : "";
  return `Put ${files(report.files)} back as they were before this mission? Files edited since it ended are left alone.${commits} What left this folder, such as a push, a message or an install, is not undone.`;
}

export function undoneText(undone) {
  const kept = undone.kept.length ? ` ${files(undone.kept.length)} edited since left as they are: ${undone.kept.join(", ")}.` : "";
  return `Undone: ${files(undone.restored.length)} put back.${kept}`;
}
