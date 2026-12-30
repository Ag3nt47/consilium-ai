import type { FeatureContext } from "../registry";

/** The name of an AI; its id when it is no longer set up. */
export const nameIn = (ctx: FeatureContext) => (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
