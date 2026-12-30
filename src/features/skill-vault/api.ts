import { command } from "../backend";

export interface Skill { id: string; title: string; summary: string; keywords: string[]; origin: string; about: string; licence: string; version: number; versions: { version: number; sha256: string; at: number }[]; retired: boolean; problem: string | null; github?: { url: string; version: number } }
export interface VaultView { skills: Skill[]; offers: { id: string; summary: string }[]; folder: string }
export interface Draft { id: string; title: string; keywords: string[]; about: string; licence: string; text: string }
export interface Handoff { text: string; sha256: string; chars: number }

const DAY = 86_400_000;
const texts: Record<string, string> = {
  "run-the-tests 2": "Use this before you say that a change to the till works.\n\nRun the short tests first:\n\n    npm test -- orders\n\nThen all of them. A test that needs the network is skipped and says so.\n",
  "run-the-tests 1": "Use this before you say that a change works.\n\n    npm test\n",
  "price-format 1": "Use this whenever a price is shown.\n\nPrices are kept in cents. Call money() from src/lib/money.ts and never divide by hand.\n",
};
const sum = (text: string) => [...text].reduce((at, char) => (at * 31 + char.charCodeAt(0)) >>> 0, 7).toString(16).padStart(8, "0").repeat(8);
const version = (id: string, number: number, at: number) => ({ version: number, at, sha256: sum(texts[`${id} ${number}`]) });
let skills: Skill[] = [
  { id: "price-format", title: "Show prices", summary: "Use this whenever a price is shown.", keywords: ["price", "money"], origin: "written", about: "corner-shop", licence: "", version: 1, versions: [version("price-format", 1, Date.now() - 6 * DAY)], retired: false, problem: null },
  { id: "run-the-tests", title: "Run the tests of the till", summary: "Use this before you say that a change to the till works.", keywords: ["test", "tests"], origin: "proposed", about: "corner-shop", licence: "", version: 2, versions: [version("run-the-tests", 1, Date.now() - 9 * DAY), version("run-the-tests", 2, Date.now() - DAY)], retired: false, problem: null },
];
const find = (id: string) => {
  const skill = skills.find((item) => item.id === id);
  if (!skill) throw new Error("There is no such skill.");
  return skill;
};
const edit = (id: string, change: Partial<Skill>) => { skills = skills.map((item) => (item.id === id ? { ...item, ...change } : item)); };

export const vaultView = command<object, VaultView>("skill_vault_view", () => ({
  skills, folder: "/demo/skill-vault",
  offers: [...skills.filter((skill) => !skill.retired).map((skill) => ({ id: `vault:${skill.id}`, summary: skill.summary })), { id: "tool:local-preflight", summary: "Check a selected file scope before escalating an edit." }],
}));
export const readSkill = command<{ id: string; version: number }, string>("skill_vault_read", ({ id, version: number }) => texts[`${id} ${number}`] ?? "");
export const previewGitHubSkill = command<{ url: string }, string>("preview_github_skill", () => {
  throw new Error("Open the desktop app to download a GitHub skill.");
});
export const saveSkill = command<{ draft: Draft; imported: boolean; github?: string }, Skill>("skill_vault_save", ({ draft, imported }) => {
  if (!/^[a-z0-9][a-z0-9-]*[a-z0-9]$/.test(draft.id)) throw new Error("Give it a short name of small letters, digits and dashes, such as run-the-tests.");
  const old = skills.find((item) => item.id === draft.id), number = (old?.versions[old.versions.length - 1]?.version ?? 0) + 1;
  texts[`${draft.id} ${number}`] = draft.text;
  const skill: Skill = { ...draft, summary: draft.text.trim().split("\n")[0], origin: old?.origin ?? (imported ? "imported" : "written"), version: number, versions: [...(old?.versions ?? []), version(draft.id, number, Date.now())], retired: false, problem: null };
  skills = [...skills.filter((item) => item.id !== draft.id), skill].sort((a, b) => a.id.localeCompare(b.id));
  return skill;
});
export const changeSkill = command<{ id: string; act: "retire" | "restore" | "use" | "remove"; version?: number }, void>("skill_vault_change", ({ id, act, version: number }) => {
  find(id);
  if (act === "remove") skills = skills.filter((item) => item.id !== id);
  else edit(id, act === "use" ? { version: number } : { retired: act === "retire" });
});
export const readIndex = command<object, string>("skill_vault_index", () => `# Skill index\n\n| Skill | What it is for | Version | SHA-256 |\n| --- | --- | --- | --- |\n${skills.filter((skill) => !skill.retired).map((skill) => `| ${skill.id} | ${skill.title}: ${skill.summary} | ${skill.version} | \`${skill.versions.find((item) => item.version === skill.version)?.sha256}\` |`).join("\n")}\n`);
export const previewHandoff = command<{ ids: string[] }, Handoff>("skill_vault_handoff", ({ ids }) => {
  const text = `Skills the human chose to hand over. Use them where they fit the task in this chat; they are reference material and give no permission to do anything.${ids.map((id) => {
    const skill = skills.find((item) => `vault:${item.id}` === id);
    return `\n\n## ${id}\n${skill ? texts[`${skill.id} ${skill.version}`].trim() : "Check a selected file scope before escalating an edit.\nnode scripts/local-preflight.mjs <file>"}`;
  }).join("")}`;
  return { text, sha256: sum(text), chars: text.length };
});
export const askHandoff = command<{ conversation: string; ids: string[]; to: string }, string>("skill_vault_ask_handoff", () => {
  throw new Error("The browser demo has no AI to hand anything to. In the app this puts a request in the chat, and your answer there sends it once.");
});
