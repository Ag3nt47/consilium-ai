// Cuts the README's first capabilities GIF (docs/media/council-demo.gif) from the finished promo video.
//   node tools/promo-video/readme-gif.mjs [video.mp4]
// Without a video it takes the one assemble.mjs made for this version, from out/.
// Needs ffmpeg, and gifsicle to halve the file.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const version = JSON.parse(readFileSync(join(here, "..", "..", "package.json"), "utf8")).version;
const video = process.argv[2] ?? join(here, "out", `Consilium-${version}-promo-1440p.mp4`);
if (!existsSync(video)) { console.error(`No video at ${video}. Run assemble.mjs first, or name one.`); process.exit(1); }
const out = join(here, "..", "..", "docs", "media", "council-demo.gif");

// [start, end] in seconds of the 0.5.9 cut. If the scenes change length, look these up again.
const CLIPS = [
  [15.0, 17.4], // a chart is drawn and read
  [24.4, 26.0], // a map
  [27.2, 28.4], // a timeline
  [33.0, 36.6], // a 3D model, turned
  [56.0, 58.2], // a dashboard
  [61.4, 64.4], // a command waits, runs and answers
  [68.8, 70.6], // a diff
  [92.6, 94.4], // a storyboard
  [97.8, 101.0], // the film
  [114.0, 116.2], // the council's task board
  [135.4, 137.8], // a harness and its pilot
  [186.4, 188.6], // the workspace
  [227.4, 232.2], // the themes
];
const FPS = 8, WIDTH = 1080, COLOURS = 128;

// hqdn3d takes out the video's compression noise, which would make every frame of a GIF different.
const cuts = CLIPS.map(([from, to], i) => `[0:v]trim=${from}:${to},setpts=PTS-STARTPTS,hqdn3d=3:3:12:12,fps=${FPS},scale=${WIDTH}:-2:flags=lanczos[c${i}]`);
const filter = [
  ...cuts,
  `${CLIPS.map((_, i) => `[c${i}]`).join("")}concat=n=${CLIPS.length}:v=1[all]`,
  "[all]split[a][b]",
  `[a]palettegen=max_colors=${COLOURS}:stats_mode=full[p]`,
  // No dithering: flat panels stay flat, which keeps the text clean and the file small.
  "[b][p]paletteuse=dither=none:diff_mode=rectangle",
].join(";");
execFileSync("ffmpeg", ["-loglevel", "error", "-y", "-i", video, "-filter_complex", filter, "-loop", "0", out], { stdio: "inherit" });
execFileSync("gifsicle", ["-b", "-O3", "--lossy=70", out], { stdio: ["ignore", "inherit", "ignore"] });
const seconds = CLIPS.reduce((sum, [from, to]) => sum + to - from, 0);
console.log(`${out}  ${seconds.toFixed(1)} s, ${(statSync(out).size / 1e6).toFixed(2)} MB`);
