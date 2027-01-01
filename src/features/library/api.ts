import { command } from "../backend";

export interface LeftOut { large: number; private: number; beyond: number }
export interface ModelState { model: string; kept: number; bytes: number; problem: string }
export type How = "words" | "meaning" | "both";
export interface Hit { path: string; start: number; end: number; heading: string; text: string; how: How; modified: number; tags: string[]; linked_from: number }
export interface Answer { hits: Hit[]; files: number; passages: number; left_out: LeftOut; model: ModelState; problem: string | null }
export interface Source { id: string; kind: "project" | "vault" | "shared"; name: string; path: string; there: boolean; for_ais: boolean; shared: boolean }
export interface Sources { sources: Source[]; found: { name: string; path: string }[]; model: ModelState }
export interface Around { from: number; lines: string[]; of: number; linked_from: string[] }
export interface Place { computer: string; folder: string; path: string; start: number; end: number; modified: number }
export interface Merged extends Place { heading: string; text: string; how: How; also: Place[]; older: Place[] }
export interface Together { hits: Merged[]; computers: { name: string; found: number; problem: string | null }[] }
export interface Computer { node_id: string; name: string; connected: boolean }
export interface Compared { same: number; differ: number; only_here: number; only_there: number; changed: { path: string; newer_here: boolean | null }[]; here: string[]; there: string[] }
type In = { conversation: string | null; source: string };

// Invented files for the browser demo: a small project and a vault of notes.
const DAY = 86_400_000;
const file = (path: string, heading: string, start: number, text: string, more: Partial<Hit> = {}): Hit =>
  ({ path, heading, start, end: start + text.split("\n").length - 1, text, how: "words", modified: Date.now() - 3 * DAY, tags: [], linked_from: 0, ...more });
const PROJECT = [
  file("docs/release.md", "Release > Signing the installer", 41, "## Signing the installer\nThe installer is signed after the build and before the upload.\nA build without a signature is never uploaded: the last step refuses it."),
  file("scripts/sign.mjs", "function signInstaller", 12, "export async function signInstaller(file) {\n  const certificate = await findCertificate();\n  if (!certificate) throw new Error(\"There is no certificate, so nothing was signed.\");\n  return run(\"sign\", [\"--certificate\", certificate, file]);\n}", { how: "both" }),
  file("docs/known-issues.md", "Known issues > Updates", 88, "### A new version asks twice\nThe system asks again when the program's maker changed. It is the same question, shown for the new signature.", { how: "meaning", modified: Date.now() - 40 * DAY }),
];
const NOTES = [
  file("Projects/Release checklist.md", "Release checklist > Before", 9, "## Before\n- [ ] Read the notes aloud once\n- [ ] Sign the installer on the desk computer\n- [ ] Ask Mira to try it. See [[Trial run]]", { tags: ["project/release", "checklist"], linked_from: 3 }),
  file("Garden/Tulips.md", "Tulips", 6, "# Tulips\nThe parrot tulips go in the ground in November, twice as deep as they are high.", { tags: ["garden"], linked_from: 1, modified: Date.now() - 50 * DAY }),
];
const MODEL: ModelState = { model: "nomic-embed-text", kept: 1_912, bytes: 1_588_000, problem: "" };
let vaults: Source[] = [{ id: "demo-vault", kind: "vault", name: "Second brain", path: "/home/you/Second brain", there: true, for_ais: false, shared: false }];
let project: Source = { id: "project", kind: "project", name: "consilium-ai", path: "/home/you/consilium-ai", there: true, for_ais: false, shared: true };
// The project of another conversation that linked computers may search.
let elsewhere: Source[] = [{ id: "demo-shared", kind: "shared", name: "old-site", path: "/home/you/old-site", there: true, for_ais: false, shared: true }];
let found = [{ name: "Recipes", path: "/home/you/Recipes" }];
const matching = (hits: Hit[], query: string) => {
  const words = query.toLowerCase().split(/\s+/).filter((word) => word.length > 2);
  const tags = words.filter((word) => word.startsWith("tag:")).map((word) => word.slice(4).replace("#", "")), rest = words.filter((word) => !word.startsWith("tag:"));
  return hits.filter((hit) => tags.every((tag) => hit.tags.some((own) => own === tag || own.startsWith(`${tag}/`))) && (!rest.length || rest.some((word) => `${hit.path} ${hit.text}`.toLowerCase().includes(word.replace(/s$/, "")))));
};
const corpus = (source: string) => (source === "project" ? PROJECT : source === "demo-shared" ? [] : NOTES);

export const sources = command<{ conversation: string | null }, Sources>("library_sources", () => ({ sources: [project, ...vaults, ...elsewhere], found, model: MODEL }));
export const prepare = command<In & { expected: string }, Pick<Answer, "files" | "passages" | "left_out">>("library_prepare", ({ source }) => ({
  files: source === "project" ? 412 : 118, passages: source === "project" ? 1640 : 272, left_out: { large: 9, private: 2, beyond: 0 },
}));
export const search = command<In & { query: string }, Answer>("library_search", ({ source, query }) => ({
  hits: matching(corpus(source), query), model: MODEL, problem: null, ...(source === "project" ? { files: 412, passages: 1_640, left_out: { large: 9, private: 2, beyond: 0 } } : { files: 118, passages: 272, left_out: { large: 0, private: 0, beyond: 0 } }),
}));
export const readAround = command<In & { path: string; start: number; end: number }, Around>("library_read", ({ source, path }) => {
  const hit = corpus(source).find((one) => one.path === path);
  if (!hit) throw new Error("That file is not in the folder any more.");
  return { from: hit.start - 2, lines: ["", "", ...hit.text.split("\n"), "", "The demo shows no more of this file."], of: hit.end + 60, linked_from: hit.linked_from ? ["Trial run", "Week 48", "Second brain"].slice(0, hit.linked_from) : [] };
});
export const showFile = command<In & { path: string; obsidian: boolean }, void>("library_show", () => { throw new Error("The demo has no files to open."); });
export const addVault = command<{ path: string }, void>("library_vault_add", ({ path }) => {
  vaults = [...vaults, { id: path, kind: "vault", name: path.split("/").pop() ?? path, path, there: true, for_ais: false, shared: false }];
  found = found.filter((one) => one.path !== path);
});
export const removeVault = command<{ id: string }, void>("library_vault_remove", ({ id }) => { vaults = vaults.filter((one) => one.id !== id); });
export const tick = command<{ conversation: string | null; id: string; what: "for_ais" | "shared"; on: boolean }, void>("library_tick", ({ id, what, on }) => {
  if (id === "project") project = { ...project, [what]: on };
  if (what === "shared" && !on) elsewhere = elsewhere.filter((one) => one.id !== id);
  vaults = vaults.map((one) => (one.id === id ? { ...one, [what]: on } : one));
});
export const forget = command<object, void>("library_forget", () => { MODEL.kept = 0; MODEL.bytes = 0; });

export const computers = command<object, Computer[]>("peer_library_computers", () => [{ node_id: "laptop", name: "Laptop", connected: true }, { node_id: "studio", name: "Studio", connected: false }]);
export const searchLinked = command<In & { query: string }, Together>("peer_library_search", ({ source, query }) => {
  const place = (computer: string, hit: Hit, modified = hit.modified): Place => ({ computer, folder: "consilium-ai", path: hit.path, start: hit.start, end: hit.end, modified });
  return {
    hits: matching(corpus(source), query).map((hit, at) => ({
      ...place(at === 1 ? "Laptop" : "", hit), heading: hit.heading, text: hit.text, how: hit.how, also: at === 0 ? [place("Laptop", hit)] : [], older: at === 1 ? [place("", hit, hit.modified - 9 * DAY)] : [],
    })),
    computers: [{ name: "Laptop", found: 2, problem: null }, { name: "Studio", found: 0, problem: "It is not connected." }],
  };
});
export const foldersThere = command<{ nodeId: string }, string[]>("peer_library_folders", () => ["consilium-ai", "Notes"]);
export const compareFolder = command<In & { nodeId: string; folder: string }, Compared>("peer_library_compare", () => ({
  same: 407, differ: 3, only_here: 1, only_there: 1, changed: [{ path: "docs/release.md", newer_here: false }, { path: "scripts/sign.mjs", newer_here: true }, { path: "docs/checklist.md", newer_here: null }], here: ["scripts/sign-trial.mjs"], there: ["docs/old-plan.md"],
}));
