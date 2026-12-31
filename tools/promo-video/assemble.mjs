// Cut the recorded scenes into the finished video: fades, narration, music, captions and the
// text that goes with it on YouTube.
//
//   node assemble.mjs [scenes folder, default out/final]
//
// PROMO_PYTHON names the Python that has numpy and soundfile (it makes the music).

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const scenesDir = resolve(process.argv[2] ?? join(here, "out", "final"));
const build = join(here, "out", "build");
const voiceDir = join(here, "out", "voice");
const python = process.env.PROMO_PYTHON ?? "python3";
const VERSION = JSON.parse(readFileSync(join(here, "..", "..", "package.json"), "utf8")).version;
const NAME = `Consilium-${VERSION}-promo-1440p`;
mkdirSync(build, { recursive: true });

/** The scenes in order, each with the chapter it opens on YouTube. */
const SCENES = [
  ["intro", "Every AI you use, in one room"],
  ["ask", "Ask for anything: charts, maps, 3D models, dashboards"],
  ["control", "You stay in control: commands, diffs, approvals, Auto-run"],
  ["film", "One prompt to a short film"],
  ["council", "The council: models, shared tasks, Red Team and harnesses (new in 0.5.9)"],
  ["local", "Local AI that stays on the job"],
  ["away", "While you're away: Mission, Night shift, Research"],
  ["work", "Project Workspace, search and tools"],
  ["more", "More menus: modules, system status, feature requests, updates"],
  ["link", "Every computer: sync, mesh recovery, Signal"],
  ["style", "Themes and voice chat"],
  ["news", "Also fixed in 0.5.9"],
  ["outro", "Free and open source: download"],
];

const run = (command, args) => new Promise((done, fail) => {
  const child = spawn(command, args, { stdio: ["ignore", "ignore", "pipe"] });
  let said = "";
  child.stderr.on("data", (chunk) => { said = (said + chunk).slice(-3000); });
  child.on("close", (code) => (code === 0 ? done() : fail(new Error(`${command} ${args.slice(0, 6).join(" ")}…\n${said}`))));
});
const stamp = (seconds, srt = false) => {
  const whole = Math.floor(seconds), ms = Math.round((seconds - whole) * 1000);
  const h = Math.floor(whole / 3600), m = Math.floor((whole % 3600) / 60), s = whole % 60;
  const two = (n) => String(n).padStart(2, "0");
  return srt ? `${two(h)}:${two(m)}:${two(s)},${String(ms).padStart(3, "0")}` : `${h ? `${h}:${two(m)}` : m}:${two(s)}`;
};

// 1. Where each scene and each spoken line falls.
const voice = JSON.parse(readFileSync(join(voiceDir, "voice.json"), "utf8"));
let clock = 0;
const scenes = SCENES.map(([name, chapter]) => {
  const report = JSON.parse(readFileSync(join(scenesDir, `${name}.json`), "utf8"));
  if (report.missed?.length || report.problems?.length) console.log(`! ${name}: ${[...(report.missed ?? []), ...(report.problems ?? [])].join(" | ").slice(0, 300)}`);
  const seconds = report.frames / report.fps;
  const scene = { name, chapter, start: clock, seconds, fps: report.fps, beats: report.beats.map((beat) => ({ ...beat, at: clock + beat.start })) };
  clock += seconds;
  return scene;
});
const total = clock;
const lines = scenes.flatMap((scene) => scene.beats);
console.log(`${scenes.length} scenes, ${stamp(total)} in all, ${lines.length} spoken lines`);

// 2. Each scene again, with a short fade at either end, at the size the video is published in.
const fades = (scene, index) => {
  const fadeIn = index === 0 ? 0.7 : 0.22, fadeOut = index === scenes.length - 1 ? 1.2 : 0.22;
  return `fade=t=in:st=0:d=${fadeIn},fade=t=out:st=${(scene.seconds - fadeOut).toFixed(3)}:d=${fadeOut}`;
};
const encode = (scene, index) => run("ffmpeg", ["-y", "-i", join(scenesDir, `${scene.name}.mp4`), "-vf", fades(scene, index),
  "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p", "-r", String(scene.fps), "-g", String(scene.fps * 2),
  "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-video_track_timescale", "15360", "-an", join(build, `${scene.name}.mp4`)]);
for (let i = 0; i < scenes.length; i += 2) await Promise.all(scenes.slice(i, i + 2).map((scene, k) => encode(scene, i + k)));
writeFileSync(join(build, "scenes.txt"), scenes.map((scene) => `file '${join(build, `${scene.name}.mp4`)}'`).join("\n") + "\n");
await run("ffmpeg", ["-y", "-f", "concat", "-safe", "0", "-i", join(build, "scenes.txt"), "-c", "copy", join(build, "video.mp4")]);
console.log("picture cut");

// 3. The narration, every line at its moment.
const inputs = lines.flatMap((line) => ["-i", join(voiceDir, `${line.id}.wav`)]);
const delayed = lines.map((line, i) => `[${i}:a]aresample=48000,aformat=channel_layouts=stereo,adelay=${Math.round(line.at * 1000)}:all=1[v${i}]`).join(";");
await run("ffmpeg", ["-y", ...inputs, "-filter_complex", `${delayed};${lines.map((_, i) => `[v${i}]`).join("")}amix=inputs=${lines.length}:normalize=0:dropout_transition=0,apad=whole_dur=${total.toFixed(3)}[out]`,
  "-map", "[out]", "-t", total.toFixed(3), "-c:a", "pcm_s16le", join(build, "narration.wav")]);

// 4. The music, and the two together: the music steps back while the voice speaks.
execFileSync(python, [join(here, "music.py"), total.toFixed(2), join(build, "music.wav")], { stdio: "inherit" });
const mix = [
  "[0:a]highpass=f=70,acompressor=threshold=-21dB:ratio=3:attack=5:release=140:makeup=3,asplit=2[say][key]",
  "[1:a]volume=-13dB[bed]",
  "[bed][key]sidechaincompress=threshold=0.02:ratio=5:attack=40:release=650[ducked]",
  "[say][ducked]amix=inputs=2:normalize=0[out]",
].join(";");
await run("ffmpeg", ["-y", "-i", join(build, "narration.wav"), "-i", join(build, "music.wav"), "-filter_complex", mix, "-map", "[out]", "-c:a", "pcm_s24le", join(build, "mix.wav")]);
// One fixed gain brings the whole mix to the loudness YouTube plays at, so the music between
// lines is not pulled up the way a loudness filter that follows the sound would pull it.
const heard = spawnSync("ffmpeg", ["-hide_banner", "-i", join(build, "mix.wav"), "-af", "ebur128", "-f", "null", "-"], { encoding: "utf8" }).stderr;
const loudness = Number([...heard.matchAll(/I:\s+(-?[\d.]+) LUFS/g)].pop()?.[1] ?? -20);
const gain = (-15 - loudness).toFixed(1);
console.log(`mix is ${loudness} LUFS, gain ${gain} dB`);
await run("ffmpeg", ["-y", "-i", join(build, "mix.wav"), "-af", `volume=${gain}dB,alimiter=limit=0.84:attack=5:release=80:level=false,aresample=48000`, "-c:a", "pcm_s16le", join(build, "sound.wav")]);
const finished = join(here, "out", `${NAME}.mp4`);
await run("ffmpeg", ["-y", "-i", join(build, "video.mp4"), "-i", join(build, "sound.wav"), "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "256k",
  "-shortest", "-movflags", "+faststart", "-metadata", `title=Consilium ${VERSION}`, finished]);
console.log(`video: ${finished}`);

// 5. Captions: each line cut at its sentences, timed by their share of the words.
const cues = [];
for (const line of lines) {
  const text = voice[line.id].text;
  const parts = [];
  for (const sentence of text.match(/[^.?!]+[.?!]+["']?\s*|[^.?!]+$/g) ?? [text]) {
    const last = parts[parts.length - 1];
    if (last && (last + sentence).trim().length <= 84) parts[parts.length - 1] = last + sentence;
    else parts.push(sentence);
  }
  let at = line.at;
  for (const part of parts) {
    const share = line.duration * (part.length / text.length);
    cues.push({ from: at, to: at + share - 0.04, text: part.trim() });
    at += share;
  }
}
const wrap = (text) => {
  if (text.length <= 46) return text;
  const middle = text.length / 2;
  const spaces = [...text.matchAll(/ /g)].map((found) => found.index);
  const cut = spaces.reduce((best, index) => (Math.abs(index - middle) < Math.abs(best - middle) ? index : best), spaces[0]);
  return `${text.slice(0, cut)}\n${text.slice(cut + 1)}`;
};
writeFileSync(join(here, "out", `${NAME}.srt`), cues.map((cue, i) => `${i + 1}\n${stamp(cue.from, true)} --> ${stamp(cue.to, true)}\n${wrap(cue.text)}\n`).join("\n"));

// 6. The chapters, for the description.
const chapters = scenes.map((scene) => `${stamp(Math.floor(scene.start + (scene.start ? 0.5 : 0)))} ${scene.chapter}`).join("\n");
writeFileSync(join(build, "chapters.txt"), chapters + "\n");
console.log(chapters);

// 7. The page of text for YouTube: titles, description with those chapters, tags.
const page = readFileSync(join(here, "youtube.txt"), "utf8").replaceAll("{{VERSION}}", VERSION).replace("{{CHAPTERS}}", chapters);
writeFileSync(join(here, "out", `${NAME}-youtube.txt`), page);
