import type { ReactNode } from "react";
import type { Tone } from "./Badge";

/** A measured amount with its name and figure. Without a `value` it says that the amount is not known yet. */
export function Meter({ label, value, max = 100, text, tone = "info" }: {
  label: string; value: number | null; max?: number; text?: ReactNode; tone?: Tone;
}) {
  const share = value === null || !(max > 0) ? null : Math.max(0, Math.min(1, value / max));
  const said = text ?? (share === null ? "Not known yet" : `${Math.round(share * 100)}%`);
  return (
    <div className="kit kit-meter" data-tone={tone}>
      <span className="kit-meter-label" aria-hidden="true">{label}</span>
      <span className="kit-meter-text" aria-hidden="true">{said}</span>
      <div className="kit-meter-track" role={share === null ? "img" : "meter"} aria-label={share === null ? `${label}: ${typeof said === "string" ? said : "not known yet"}` : label}
        aria-valuemin={share === null ? undefined : 0} aria-valuemax={share === null ? undefined : max}
        aria-valuenow={share === null ? undefined : share * max} aria-valuetext={share !== null && typeof said === "string" ? said : undefined}>
        {share !== null && <span style={{ transform: `scaleX(${share})` }} />}
      </div>
    </div>
  );
}
