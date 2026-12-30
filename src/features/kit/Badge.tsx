import type { ReactNode } from "react";

/**
 * What a colour means, everywhere in the kit. `plain` says nothing special, `off` is out of use.
 * Each tone has a mark of its own shape too, so none is told by colour alone.
 */
export type Tone = "plain" | "good" | "busy" | "info" | "warn" | "bad" | "off";

/** The mark of a tone: a filled dot, a running bar, a ring, a triangle, a cross. */
export function Lamp({ tone }: { tone: Tone }) {
  return <span className="kit-lamp" data-tone={tone} aria-hidden="true" />;
}

export function Badge({ tone = "plain", mark = false, title, children }: { tone?: Tone; mark?: boolean; title?: string; children: ReactNode }) {
  return <span className="kit-badge" data-tone={tone} title={title}>{mark && <Lamp tone={tone} />}{children}</span>;
}
