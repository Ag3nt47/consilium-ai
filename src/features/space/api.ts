import { command } from "../backend";

export interface Code { files: { path: string; lines: number }[]; uses: [number, number][]; left_out: number }
export interface Commit { id: string; parents: string[]; ts: number; by: string; subject: string; refs: string[] }
export interface History { commits: Commit[]; cut: boolean }

// Invented, for the browser demo: a small project of a trail map.
const paths = ["src/main.tsx:40", "src/App.tsx:420", "src/api.ts:210", "src/map/Map.tsx:380", "src/map/tiles.ts:140", "src/map/route.ts:260", "src/map/marker.ts:70", "src/ui/Button.tsx:60", "src/ui/Panel.tsx:110", "src/ui/theme.css:300", "src/data/trail.ts:180", "src/data/weather.ts:95", "server/app.py:240", "server/routes/trail.py:150", "server/routes/join.py:120", "server/store/db.py:310", "server/store/models.py:130", "tests/route.test.ts:90", "tests/join.test.ts:75", "scripts/build.mjs:55"];
const uses: [number, number][] = [[0, 1], [0, 9], [1, 2], [1, 3], [1, 7], [1, 8], [1, 10], [3, 4], [3, 5], [3, 6], [3, 8], [5, 10], [10, 2], [11, 2], [1, 11], [12, 13], [12, 14], [13, 15], [14, 15], [15, 16], [13, 16], [14, 16], [17, 5], [18, 2], [8, 7]];
export const readCode = command<{ conversation: string }, Code>("spatial_code", () => ({ files: paths.map((one) => { const [path, lines] = one.split(":"); return { path, lines: Number(lines) }; }), uses, left_out: 0 }));

const demoHistory = (): History => {
  const said: [string, string[], string, string[]][] = [
    ["m9", ["m8", "f3"], "Merge the elevation chart", ["main"]], ["f3", ["f2"], "Draw the summit marker", ["elevation"]], ["m8", ["m7"], "Fix a gate time", []], ["p2", ["p1"], "Try offline tiles", ["offline"]], ["f2", ["f1"], "Read heights with the track", []],
    ["p1", ["m7"], "Keep tiles on the phone", []], ["f1", ["m6"], "Start the elevation chart", []], ["m7", ["m6", "j2"], "Merge the join form", ["v1.1"]], ["j2", ["j1"], "Say why a name is refused", []], ["j1", ["m5"], "Add the join form", []],
    ["m6", ["m5"], "Show the weather at the summit", []], ["m5", ["m4"], "Move the map to its own part", []], ["m4", ["m3"], "Draw the route", ["v1.0"]], ["m3", ["m2"], "Load map tiles", []], ["m2", ["m1"], "Add the first page", []], ["m1", [], "Begin", []],
  ];
  return { cut: false, commits: said.map(([id, parents, subject, refs], at) => ({ id, parents, subject, refs, by: at % 3 ? "Ada Example" : "Claude", ts: Date.now() - at * 7_200_000 })) };
};
export const readHistory = command<{ conversation: string }, History>("spatial_history", demoHistory);
