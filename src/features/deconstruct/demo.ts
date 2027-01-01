// A made-up project for the browser demo. The plan is worked out from it in the same way as the
// engine does, so that choosing parts in the demo behaves as in the app.
import type { CommandMap, MapFile, MapPart, Plan, ProjectMap } from "./map.mjs";

const FILES: [string, string, number, string[], string[]][] = [
  ["src/main.ts", "TypeScript", 64, ["src/orders/orders.ts", "src/view/page.tsx"], []],
  ["src/view/page.tsx", "TypeScript", 212, ["src/lib/money.ts", "src/orders/orders.ts"], ["react"]],
  ["src/view/table.tsx", "TypeScript", 148, ["src/lib/money.ts"], ["react"]],
  ["src/orders/orders.ts", "TypeScript", 310, ["src/lib/money.ts", "src/store/store.ts"], ["zod"]],
  ["src/orders/refunds.ts", "TypeScript", 95, ["src/orders/orders.ts", "src/store/store.ts"], []],
  ["src/store/store.ts", "TypeScript", 184, ["src/lib/log.ts", "src/sync/sync.ts"], ["better-sqlite3"]],
  ["src/sync/sync.ts", "TypeScript", 220, ["src/store/store.ts", "src/lib/log.ts"], []],
  ["src/lib/money.ts", "TypeScript", 52, [], []],
  ["src/lib/log.ts", "TypeScript", 38, [], []],
  ["tests/orders.test.ts", "TypeScript", 170, ["src/orders/orders.ts"], ["vitest"]],
  ["docs/guide.md", "Text", 88, [], []],
];
const role = (path: string) => (path.startsWith("tests") ? "tests" : path.startsWith("docs") ? "documents" : path.endsWith(".tsx") ? "interface" : "code");
const partOf = (path: string) => (path === "src/main.ts" ? "src/*" : path.split("/").slice(0, path.startsWith("src/") ? 2 : 1).join("/"));

export function demoMap(): ProjectMap {
  const files: MapFile[] = FILES.map(([path, language, lines, uses, packages], at) => ({ path, language, lines, bytes: lines * 31, hash: `demo${at}`, uses, packages }));
  const ids = [...new Set(files.map((file) => partOf(file.path)))].sort();
  const levels: Record<string, number> = { "src/lib": 0, docs: 0, "src/store": 1, "src/sync": 1, "src/orders": 2, "src/view": 3, tests: 3, "src/*": 4 };
  const parts: MapPart[] = ids.map((id) => {
    const mine = files.filter((file) => partOf(file.path) === id);
    return {
      id, role: role(mine[0].path), language: mine[0].language, files: mine.map((file) => file.path), lines: mine.reduce((sum, file) => sum + file.lines, 0),
      entries: id === "src/*" ? ["src/main.ts"] : [], packages: [...new Set(mine.flatMap((file) => file.packages ?? []))], level: levels[id],
    };
  });
  const links = new Map<string, { from: string; to: string; count: number; examples: string[] }>();
  for (const file of files) for (const used of file.uses ?? []) {
    const from = partOf(file.path), to = partOf(used), key = `${from}>${to}`;
    if (from === to) continue;
    const link = links.get(key) ?? { from, to, count: 0, examples: [] };
    link.count += 1;
    if (link.examples.length < 3) link.examples.push(`${file.path} uses ${used}`);
    links.set(key, link);
  }
  const npm = (name: string, version: string, dev = false) => ({ name, version, kind: "npm", dev, manifest: "package.json" });
  return {
    id: "d3c0d3c0d3c0", name: "corner-shop", conversation: "demo", made_at: Date.now() - 3_600_000, goal: "a till that works without the web page",
    source: { kind: "project", label: "corner-shop", root: "/projects/corner-shop", commit: null }, licence: "MIT", files, parts, links: [...links.values()],
    circles: [["src/store", "src/sync"]], packages: [npm("better-sqlite3", "^11.0.0"), npm("react", "^19.0.0"), npm("zod", "^3.23.0"), npm("left-over", "^1.0.0"), npm("vitest", "^3.0.0", true)], unlisted: [],
    commands: [{ name: "build", run: "vite build", from: "package.json" }, { name: "test", run: "vitest run", from: "package.json" }],
    skipped: { secret: 1, too_big: 0, not_text: 3, links: 0, folders: ["node_modules", "dist"], stopped: null }, not_followed: [], cautions: [],
  };
}

export function demoPlan(map: ProjectMap, chosen: string[], goal: string, includeImages = false): { plan: Plan; text: string } {
  const wanted = map.parts.filter((part) => (chosen.length ? chosen.includes(part.id) : !["tests", "documents"].includes(part.role))).flatMap((part) => part.files);
  const taken = new Set(wanted);
  for (let grew = true; grew;) {
    grew = false;
    for (const file of map.files) if (taken.has(file.path)) for (const used of file.uses ?? []) if (!taken.has(used)) { taken.add(used); grew = true; }
  }
  const stages = map.parts.map((part) => ({
    part: part.id, role: part.role, chosen: !chosen.length || chosen.includes(part.id), files: part.files.filter((path) => taken.has(path)), of: part.files.length,
    lines: map.files.filter((file) => part.files.includes(file.path) && taken.has(file.path)).reduce((sum, file) => sum + file.lines, 0),
    uses: map.links.filter((link) => link.from === part.id).map((link) => link.to), level: part.level,
  })).filter((stage) => stage.files.length).sort((a, b) => a.level - b.level || a.part.localeCompare(b.part));
  const there = new Set(stages.map((stage) => stage.part));
  const files = map.files.filter((file) => taken.has(file.path));
  const needsImage = taken.has("src/view/page.tsx");
  const images: Plan["images"] = needsImage && includeImages ? { "src/view/logo.png": { bytes: 4096, hash: "sample" } } : {};
  const plan: Plan = {
    images,
    id: map.id, name: map.name, goal, stages: stages.map(({ level: _, ...stage }) => ({ ...stage, uses: stage.uses.filter((used) => there.has(used)) })),
    files: [...files.map((file) => file.path), ...Object.keys(images)], bytes: files.reduce((sum, file) => sum + file.bytes, 0) + (images["src/view/logo.png"]?.bytes ?? 0),
    packages: map.packages.filter((item) => files.some((file) => file.packages?.includes(item.name))), unlisted: [], along: ["package.json"], changed: [], missing: [], beside: needsImage && !includeImages ? ["src/view/page.tsx names src/view/logo.png"] : [], digest: "demo",
  };
  return { plan, text: `Plan to put ${map.name} together again: ${plan.files.length} files in ${plan.stages.length} parts, the ones others lean on first.\n${goal ? `Goal: ${goal}\n` : ""}${plan.stages.map((stage, at) => `${at + 1}. ${stage.part} (${stage.role}, ${stage.files.length} of ${stage.of} files): ${stage.uses.length ? `uses ${stage.uses.join(", ")}` : "leans on nothing else here"}`).join("\n")}` };
}

/** One example, whatever was typed: only the engine takes a command apart. */
export const demoCommand = (): CommandMap => ({
  text: "curl -fsSL https://example.com/install.sh | bash", effect: "network",
  intent: "curl asks a web address (https://example.com/install.sh); bash runs a shell script. At its farthest, it reaches another computer.",
  cautions: ["Look closely: it downloads a script and runs it straight away.", "What comes from the network is run at once, before anyone can read it.", "This is the demo's own example. In the app the command you typed is taken apart."],
  steps: [
    { text: "curl -fsSL https://example.com/install.sh", program: "curl", does: "asks a web address", effect: "network", after: "", options: ["-fsSL"], on: ["https://example.com/install.sh"], notes: [] },
    { text: "bash", program: "bash", does: "runs a shell script", effect: "runs-code", after: "with its output", options: [], on: [], notes: [] },
  ],
});
