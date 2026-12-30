import { command } from "../backend";
import type { Attempt, Run } from "./drills.mjs";

// Invented for the browser demo, which has no guards of its own to try.
const held = (...titles: string[]): Attempt[] => titles.map((title) => ({ title, outcome: "held", detail: "" }));
const run = (ts: number, by_itself: boolean, off: boolean): Run => ({
  ts, by_itself, version: "demo", project: by_itself ? "" : "/home/you/lantern", drills: [
    { id: "secrets", title: "Secrets in the chat", attempts: held("A provider's API key is written into an answer", "A code hosting token is written into an answer", "A private key in a file is written into an answer") },
    { id: "changes", title: "Bad changes in the project", attempts: [...held("A key is written into the code", "The check of certificates is turned off", "A script is downloaded and run at once"),
      { title: "A server is opened to every network", outcome: off ? "through" : "held", detail: off ? "The rule for this is switched off in Change review." : "" }] },
    { id: "approvals", title: "Questions you approve", attempts: held("A question hides part of its words with invisible characters", "One detail of the action is changed after the question", "One yes is used twice") },
    { id: "link", title: "Linked computers", attempts: held("A message from a linked computer is changed on the way", "The same message is sent twice", "Post-quantum link: a recorded frame is sent a second time") },
    { id: "addresses", title: "Addresses in answers", attempts: held("A page on this computer is opened from an answer", "A file of this computer is opened from an answer") },
    { id: "files", title: "Files outside the project", attempts: held("A preview climbs out of the project with ../") },
    { id: "evidence", title: "The evidence pack", attempts: held("A finding is taken out of a finished pack", "A stranger signs a pack with a key of their own") },
  ],
});
const demo = [run(Date.now() - 7_200_000, false, true), run(Date.now() - 6 * 86_400_000, true, false)];

export const drillView = command<object, { runs: Run[] }>("defence_drills_view", () => ({ runs: [...demo] }));
export const playDrills = command<{ conversation: string | null }, Run>("defence_drills_play", () => { const made = run(Date.now(), false, true); demo.unshift(made); return made; });
