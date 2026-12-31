/** One switch of the engine's list (`features_list`). Every one is off until the person turns it on. */
export interface Capability {
  id: string;
  on: boolean;
  title: string;
  /** What it does, in plain words. */
  note: string;
  /** The Settings pane it belongs to. */
  pane: string;
  /** What it needs before it can work, in words; empty when nothing. */
  needs: string;
  /** Turning it on lets the AIs do more than before, so the window asks twice. */
  widens_ai: boolean;
}
export function readFeatures(answer: unknown): Capability[];
export function demoEngine(entries: unknown): { list(): Capability[]; set(id: string, on: boolean): Capability[] };
export function takeSwitch(list: Capability[], id: string, answer: Capability[]): Capability[];
