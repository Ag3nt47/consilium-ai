export type McpState = "off" | "starting" | "running" | "stopped" | "unsupported" | "refused";

/** One tool as its server lists it: the name, one plain line of description, and its arguments. */
export interface McpTool {
  name: string;
  description: string;
  /** `path: string, head?: number`; a `?` marks an optional argument. */
  arguments: string;
}

/** One server of the servers file with its state, as `mcp.rs` sends it. Environment values are never in it. */
export interface McpServer {
  name: string;
  state: McpState;
  on: boolean;
  /** Why it is stopped, not supported or not accepted. */
  reason: string | null;
  command: string;
  args: string[];
  /** The names of its environment variables only. */
  env: string[];
  cwd: string | null;
  /** What the server calls itself, and the protocol version agreed with it. */
  server: string | null;
  protocol: string | null;
  tools: McpTool[];
  /** Tools it listed that are not offered: an unsafe name, or over a limit. */
  left_out: number;
  /** Keys of the entry that Consilium does nothing with, such as autoApprove. */
  ignored: string[];
  /** The last lines it wrote that were not protocol, with its keys masked. */
  log: string[];
  /** Times a call started it again since the last call that succeeded. */
  restarts: number;
}

export interface McpView {
  /** The servers file. */
  file: string;
  /** Why the file cannot be used, when it cannot. */
  problem: string | null;
  servers: McpServer[];
  /** Exactly what an AI without tools of its own is told; empty when no server has tools. */
  guidance: string;
}

/** One environment variable in the form. `kept` means the file's value stays unless one is typed. */
export interface McpFormEnv {
  name: string;
  value: string;
  kept: boolean;
}

export interface McpForm {
  /** The name the server had before, when one is being changed. */
  was: string | null;
  name: string;
  command: string;
  /** One argument a line. */
  args: string;
  cwd: string;
  env: McpFormEnv[];
}

/** What `mcp_server_save` takes. A null value keeps the one in the file. */
export interface McpDraft {
  name: string;
  command: string;
  args: string[];
  env: { name: string; value: string | null }[];
  cwd: string | null;
  was: string | null;
}

export type McpCallStatus = "waiting" | "running" | "ran" | "denied" | "unknown" | "invalid" | "closed";

/** One tool call as the approval box shows it, read from the stored message by `mcp.rs`. */
export interface McpCallView {
  status: McpCallStatus;
  server: string;
  tool: string;
  /** The arguments in full, as indented JSON. */
  arguments: string;
  /** The tool's own description: its server's words, cut to one line. */
  description: string;
  /** Why it cannot be run, when it cannot. */
  problem: string | null;
}

export const MCP_LANG: "mcp";
export const STATES: { id: McpState; label: string; about: string }[];
export function stateLabel(state: McpState | string): string;
export function stateAbout(state: McpState | string): string;
export function canSwitch(server: Pick<McpServer, "state">): boolean;
export function sortServers(servers: McpServer[] | undefined): McpServer[];
export function summaryWords(view: Pick<McpView, "servers"> | undefined): string;
export function commandWords(server: Pick<McpServer, "command" | "args">): string;
export function reasonWords(server: McpServer): string;
export function toolsWords(server: McpServer): string;
export function ignoredWords(server: Pick<McpServer, "ignored">): string;
export function aureliaStatus(servers: McpServer[]): string;
export function quantForm(script: string): McpForm;
export function formFor(server?: McpServer): McpForm;
export function argsFromText(text: string): string[];
export function formProblem(form: McpForm, servers?: Pick<McpServer, "name">[]): string;
export function draftFrom(form: McpForm): McpDraft;
export function saveNote(form: Pick<McpForm, "was">): string;
export function isMcpCall(fence: { lang: string; closed: boolean } | undefined): boolean;
export function isLocalMcpRequest(event: { kind: string; sender: string; via?: string | null; source_event?: string | null }): boolean;
export function mcpRef(eventId: string, index: number): string;
export function parseMcpCall(code: string): { server: string; tool: string; arguments: string } | null;
export function callHead(status: McpCallStatus | undefined): string;
export function callAnswer(status: McpCallStatus | undefined): string;
