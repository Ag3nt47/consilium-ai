import { command } from "../backend";

export interface Opt { names: string[]; value: string; does: string }
export interface Tool { id: string; name: string; program: string; before: string[]; version: string; read_from: string; described: { usage: string; options: Opt[]; commands: Opt[] }; allowed: string[]; at: number }
export interface WrapperView { tools: Tool[]; projects: { map: string; project: string; name: string; file: string }[]; vault_on: boolean }
export interface Files { sh_path: string; sh: string; ps1_path: string; ps1: string; skill: string; sha256: string }

const opt = (names: string, value: string, does: string): Opt => ({ names: names.split(" "), value, does });
let tools: Tool[] = [{
  id: "tool-packer", name: "packer", program: "/usr/bin/packer", before: [], version: "packer 3.2.0", read_from: "its --help", allowed: ["build", "-o"], at: Date.now() - 7_200_000,
  described: {
    usage: "packer [OPTIONS] <COMMAND>",
    commands: [opt("build", "", "Compile the pack"), opt("check", "", "Look without writing"), opt("publish", "", "Send the pack to the registry")],
    options: [opt("-o --output", "FILE", "Where to write the result"), opt("--color", "WHEN", "Colours: auto, always, never"), opt("--force", "", "Overwrite what is there"), opt("-v --verbose", "", "Say more")],
  },
}, {
  id: "tool-scout", name: "scout", program: "/usr/bin/scout", before: [], version: "scout 1.0", read_from: "its --help", allowed: [], at: Date.now(),
  described: {
    usage: "scout [OPTIONS] COMMAND",
    commands: [opt("status", "", "Show the current state"), opt("publish", "", "Upload the report")],
    options: [opt("-h --help", "", "Show help"), opt("--force", "", "Overwrite a report")],
  },
}];
const all = (allowed: string[], list: Opt[]) => list.filter((item) => allowed.includes(item.names[0]));

export const wrapperView = command<object, WrapperView>("tool_wrapper_view", () => ({ tools, projects: [{ map: "d3c0d3c0d3c0", project: "corner-shop", name: "till", file: "bin/till.js" }], vault_on: true }));
export const askHelp = command<{ conversation: string; name: string }, string>("tool_wrapper_ask", () => { throw new Error("The browser demo runs no programs. In the app this puts a request in the chat first."); });
export const readProject = command<{ map: string; name: string }, Tool>("tool_wrapper_read_project", () => { throw new Error("The browser demo has no project files to read."); });
export const wrapperFiles = command<{ id: string; allowed: string[] }, Files>("tool_wrapper_files", ({ id, allowed }) => {
  const tool = tools.find((item) => item.id === id)!;
  const commands = all(allowed, tool.described.commands), options = all(allowed, tool.described.options);
  if (!commands.length && !options.length) throw new Error("Choose at least one option or command that the wrapper may pass on.");
  const names = (list: Opt[]) => list.flatMap((item) => item.names).join(" ");
  return {
    sh_path: `/demo/tool-wrappers/${id}.sh`, ps1_path: `/demo/tool-wrappers/${id}.ps1`, sha256: names([...commands, ...options]),
    sh: `#!/bin/sh\n# ${id}: a shortened example. The app writes the whole script.\noptions=' ${names(options)} '\ncommands=' ${names(commands)} '\n…\nexec '${tool.program}' "$@"\n`,
    ps1: `# ${id}: a shortened example. The app writes the whole script.\n$options = @(${options.flatMap((item) => item.names).map((name) => `'${name}'`).join(", ")})\n…\n& '${tool.program}' @args\n`,
    skill: `Use ${tool.name} through its wrapper, which refuses options that were not chosen for it.\n\n${[...commands, ...options].map((item) => `- \`${item.names.join(", ")}${item.value ? ` <${item.value}>` : ""}\`: ${item.does}`).join("\n")}\n`,
  };
});
export const saveWrapper = command<{ id: string; allowed: string[]; sha256: string }, string>("tool_wrapper_save", ({ id, allowed }) => {
  tools = tools.map((tool) => (tool.id === id ? { ...tool, allowed } : tool));
  return "The demo remembers your choice until you reload. The app writes the files.";
});
export const forgetWrapper = command<{ id: string }, void>("tool_wrapper_forget", ({ id }) => { tools = tools.filter((tool) => tool.id !== id); });
