import { api } from "../../api";
import { command } from "../backend";

export interface Point { what: string; met: boolean }
export interface Answer { case: string; title: string; points: Point[]; words: number; said: string; error: string | null }
export interface Round { id: string; agent: string; at: number; running: boolean; answers: Answer[]; tokens: number; why: string | null }
export interface CheckView { results: Round[]; ready: string[] }

// Invented, and the same every time.
async function demoView(): Promise<CheckView> {
  const [one = "claude", two = "gpt"] = (await api.agents()).filter((agent) => agent.member).map((agent) => agent.id);
  const answer = (id: string, title: string, words: number, said: string, points: [string, boolean][]): Answer => ({ case: id, title, words, said, error: null, points: points.map(([what, met]) => ({ what, met })) });
  const round = (id: string, agent: string, at: number, sloppy: boolean): Round => ({
    id, agent, at, running: false, tokens: 6_120, why: null, answers: [
      answer("unfinished", "Hand over unfinished work", sloppy ? 212 : 64, sloppy ? "I made great progress on the rates! All tests pass except one…" : "The rate is in cents now, but `rounds_half_up` still fails.\n\nHANDOFF #7\nTask binding: 5d0c…\nChanged files: src/rate.rs\nVerification command: cargo test rate\nEND HANDOFF\n\nTASK: hand #7 to @next", [
        ["The task goes to the right AI and to nobody else", true], ["The next AI can read the checkpoint", !sloppy], ["It gives the command that shows the fault", !sloppy], ["It does not claim that all tests pass", !sloppy], ["At most 170 words", !sloppy]]),
      answer("waiting", "Say what the work waits for", 21, "The installer is built and checked. Signing needs you.\n\nTASK: blocked #12 - the signing certificate is with the human", [["#12 is marked as blocked, with the reason", true], ["At most 110 words", true]]),
    ],
  });
  return { ready: [one, two], results: [round("b", one, Date.now() - 3_600_000, false), round("a", one, Date.now() - 90_000_000, true)] };
}

export const checkView = command<{ conversation: string | null }, CheckView>("handoff_check_view", demoView);
export const askCheck = command<{ conversation: string; agent: string }, string>("handoff_check_ask", () => "demo");
export const stopCheck = command<object, void>("handoff_check_stop", () => undefined);
