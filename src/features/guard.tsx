// Keeps a mistake in one feature inside that feature. Its buttons, tiles and panels are drawn in the
// same window as the conversation, and React takes the whole window down when a part of it throws.
import { Component, type ReactNode } from "react";
import { sentence } from "./backend";

/** Shows nothing, or `broken`, in place of a part that threw. `onBroken` is told once. */
export class FeatureGuard extends Component<{ what: string; broken?: ReactNode; onBroken?: (why: string) => void; children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  componentDidCatch(error: unknown) {
    console.error(`${this.props.what} could not be drawn.`, error);
    this.props.onBroken?.(sentence(error));
  }
  render() { return this.state.failed ? this.props.broken ?? null : this.props.children; }
}

const told = new Set<string>();
/** What `work` gives, or `otherwise` when it throws. Each mistake is written to the console once. */
export function attempt<Result>(what: string, work: () => Result, otherwise: Result): Result {
  try { return work(); } catch (error) {
    if (!told.has(what)) { told.add(what); console.error(`${what} failed.`, error); }
    return otherwise;
  }
}
