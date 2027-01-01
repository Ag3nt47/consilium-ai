export type MonitorPollResult =
  | { source: "link"; ok: true; value: import("../../api").LinkStatus }
  | { source: "link"; ok: false; error: string }
  | { source: "tools"; ok: true; value: import("../../mcp.mjs").McpView }
  | { source: "tools"; ok: false; error: string };

export function createMonitorPollers(
  readers: { link: () => Promise<import("../../api").LinkStatus>; tools: () => Promise<import("../../mcp.mjs").McpView> },
  publish: (result: MonitorPollResult) => void,
  clock?: Pick<typeof globalThis, "setTimeout" | "clearTimeout">,
  interval?: number,
  visible?: () => boolean,
): () => void;
