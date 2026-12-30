import { useState } from "react";
import { useSignal } from "../backend";
import { useCapability } from "../capabilities";
import { nameIn } from "../measuring/names";
import type { FeatureContext } from "../registry";
import type { Decision } from "./api";

/** Who the last message went to and why, for the open conversation. */
export function RoutingStatus({ ctx }: { ctx: FeatureContext }) {
  const { on } = useCapability("electoral_routing");
  const [last, setLast] = useState<Decision | null>(null);
  useSignal<Decision>("decisions/added", (decision) => { if (decision?.what === "routing") setLast(decision); });
  if (!on) return null;
  const here = last && last.conversation === ctx.conversation && last.ballot?.decided ? last : null;
  return (
    <button type="button" className="btn ghost compact-action" title={here?.why ?? "Messages go to the AI that did best at that kind of work"} onClick={() => ctx.open("routing")}>
      {here ? `Routed to ${here.agents.map(nameIn(ctx)).join(" and ")}` : "Routing on"}
    </button>
  );
}
