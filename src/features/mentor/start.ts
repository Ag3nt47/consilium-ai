import { onSignal } from "../backend";
import { reportTile } from "../tile-reports";
import { mentorView } from "./api";

async function read() {
  const waiting = (await mentorView({}).catch(() => null))?.cases.filter((one) => one.stage === "answered").length ?? 0;
  reportTile("mentor", waiting ? { kind: "needs", text: waiting === 1 ? "1 answer to read" : `${waiting} answers to read` } : null);
}

/** The tile says when a mentor's answer waits to be read. */
export function start() {
  void read();
  return onSignal("mentor/changed", () => void read());
}
