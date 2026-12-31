import { useCapability } from "../capabilities";
import { useEngine } from "../backend";
import type { FeatureContext } from "../registry";
import { roundsView, type Preset } from "./api";

export const PRESETS: Record<Preset, string> = { offline_only: "Offline only", draft_audit: "Local draft, cloud check", consensus: "Vote on the answer" };

/** Beside the message box, because what this chat is set to decides who gets the message. */
export function RoundsButton({ ctx }: { ctx: FeatureContext }) {
  const ideas = useCapability("ideation_rounds"), presets = useCapability("swarm_presets");
  if (!ctx.conversation || (!ideas.on && !presets.on)) return null;
  return <Shown ctx={ctx} withPreset={presets.on} />;
}

function Shown({ ctx, withPreset }: { ctx: FeatureContext; withPreset: boolean }) {
  const { data } = useEngine(() => roundsView({ conversation: ctx.conversation }), "rounds/changed", [ctx.conversation]);
  const preset = withPreset && data?.preset ? PRESETS[data.preset] : null;
  return <button type="button" className={preset ? "btn small-btn on" : "btn small-btn"} title="Rounds of ideas, and how this chat shares the work" onClick={() => ctx.open("council-rounds")}>{data?.round ? "Round under way" : preset ?? "Rounds"}</button>;
}
