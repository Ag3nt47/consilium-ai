// The T. rex demo's script: one job, from a prompt to a rigged, animated, textured model with
// sound and the files a game uses. The conversation is scripted so it plays the same every time.
// Every card in it is ordinary widget data, checked and drawn by the app like any card an AI
// sends, so every button on those cards does what it does anywhere else in Consilium.
// The browser demo plays it as scene=trex, and Settings → App and updates → Play the demo plays it
// in the app (DemoDirector.tsx).
import { trexStages, type TrexStage } from "./demo-trex.ts";

export interface ScriptLine { sender: string; text: string; minutes: number; to?: string[] }

/** Who speaks in the demo. The names are the council's usual ones; nobody is asked anything. */
export const TREX_CAST = [
  { id: "gpt", name: "ChatGPT" }, { id: "claude", name: "Claude" }, { id: "gemini", name: "Gemini" },
  { id: "grok", name: "Grok" }, { id: "deepseek", name: "DeepSeek" }, { id: "llama", name: "Llama 3" },
];
export const TREX_TITLE = "T. rex for a video game";
export const TREX_PROMPT = "Make a 3D T. rex animation for a video game. It walks, runs, sneaks, attacks, roars and eats. Show me every step: concept, 3D blockout, sculpt and polygons, movement, hide and a tropical island, sound and music, and the game code. Then give me files I can use in an engine.";
export const TREX_CHANGE = "Now a cartoon version for the kids' build.";

const fenced = (lang: string, value: unknown) => `\`\`\`${lang}\n${JSON.stringify(value)}\n\`\`\``;
const widget = (widget_id: string, type: string, version: number, title: string, data: unknown) =>
  fenced("widget", { widget_id, type, version, title, lifecycle_state: "ready", source_run_id: "trex", data });
const model = (version: number, title: string, stage: TrexStage, extra: Record<string, unknown> = {}) =>
  widget("trex", "model", version, title, { ...trexStages[stage](), ...extra });

const GAME_CODE = `import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";

// trex.gltf is the file the card's "Export glTF" button saves.
const { scene: trex, animations } = await new GLTFLoader().loadAsync("trex.gltf");
world.add(trex);
const mixer = new THREE.AnimationMixer(trex);
const clips = Object.fromEntries(animations.map((clip) => [clip.name, mixer.clipAction(clip)]));
for (const once of ["Attack", "Roar"]) { clips[once].setLoop(THREE.LoopOnce); clips[once].clampWhenFinished = true; }

let now = clips.Idle.play();
function go(name) {
  if (clips[name] === now) return;
  now = clips[name].reset().crossFadeFrom(now, 0.25).play();
}
mixer.addEventListener("finished", () => go("Idle"));

// The clips walk in place, so the game moves the animal.
const speed = { Walk: 2.4, Run: 7.5, Sneak: 0.9 };
export function update(seconds, keys) {
  go(keys.attack ? "Attack" : keys.roar ? "Roar" : keys.eat ? "Eat"
    : !keys.forward ? "Idle" : keys.sneak ? "Sneak" : keys.sprint ? "Run" : "Walk");
  trex.translateX((speed[now.getClip().name] ?? 0) * seconds);
  trex.rotateY((keys.left - keys.right) * 1.2 * seconds);
  mixer.update(seconds);
}`;

export function trexScript(): ScriptLine[] {
  return [
    { sender: "human", minutes: 0.2, to: TREX_CAST.map((member) => member.id), text: TREX_PROMPT },
    { sender: "claude", minutes: 0.6, text: `Plan: eight steps, one owner each, and one model card that each of us posts again as a newer version. You watch it grow, and you can stop us at any step.\n\n${widget("trex-plan", "steps", 1, "T. rex: the plan", { steps: [
      { id: "concept", title: "Concept: size, stance, what it must do (Claude)", state: "doing" },
      { id: "blockout", title: "3D blockout: boxes for size and stance (Gemini)", state: "todo" },
      { id: "sculpt", title: "Sculpt and polygons: smooth solids, jointed (Grok)", state: "todo" },
      { id: "move", title: "Movement: seven animations (Claude)", state: "todo" },
      { id: "paint", title: "Hide, and a tropical island around it (Gemini)", state: "todo" },
      { id: "sound", title: "Sound effects and music (DeepSeek)", state: "todo" },
      { id: "code", title: "Game code that drives it (ChatGPT)", state: "todo" },
      { id: "files", title: "Files for the engine, checked (Llama 3)", state: "todo" },
    ] })}` },
    { sender: "claude", minutes: 1.2, text: `Concept. An adult, built for a third-person game: readable from far away, heavy when it moves.\n\n${widget("trex-concept", "stats", 1, "T. rex: concept", { items: [
      { label: "Length, nose to tail", value: 12.3, unit: " m" },
      { label: "Hip height", value: 3.6, unit: " m" },
      { label: "Skull", value: 1.5, unit: " m" },
      { label: "Joints that move", value: 27 },
      { label: "Movements", value: 7, note: "idle, walk, run, sneak, attack, roar, eat" },
      { label: "Walk", value: 1.6, unit: " s", note: "one stride of both legs" },
    ] })}\n\nThe tail balances the head over the hips, so the spine stays level and only the neck, jaw and tail do the acting.` },
    { sender: "gemini", minutes: 2.1, text: `Blockout: twenty boxes, only to agree the size and the stance before anyone sculpts.\n\n${model(1, "T. rex", "blockout")}` },
    { sender: "grok", minutes: 3.4, text: `Sculpt. The boxes are now smooth solids, each hung from the one it grows out of: hips, then chest, neck, skull and jaw one way, five lengths of tail the other. Teeth, claws and brows are separate, so they stay sharp.\n\nPress Wireframe to see the polygons, and the count under the model.\n\n${model(2, "T. rex", "sculpt")}` },
    { sender: "claude", minutes: 5, text: `Movement. Seven animations on those joints: Idle, Walk, Run, Sneak, Attack, Roar and Eat. Each is a handful of keys per joint: turn this much, by this second. Walk, run and sneak loop in place, so the game decides how fast the animal travels.\n\nPress a name to play it. Speed slows it down to check the footfalls.\n\n${model(3, "T. rex", "rig")}` },
    { sender: "gemini", minutes: 6.6, text: `Hide and world. Scaled olive skin with a darker pattern, a pale belly, amber eyes, a ridge of scutes. Around it: a beach, palms, rocks, a sea and a far volcano under a low sun, with shadows.\n\nThe island is marked as scenery, so it is drawn here and left out of the model's files.\n\n${model(4, "T. rex", "paint")}` },
    { sender: "deepseek", minutes: 8, text: `Sound. No audio files: each effect is a recipe of waves and noise that Consilium plays, so I chose them by ear. A low thud with grit for the footfall, a soft one for sneaking, a sawtooth roar with a tremble and a deep sine under it, a snap for the bite, a wet chomp, a growl for idling. They fire on the frame they belong to.\n\nMusic: Island Hunt, 104 beats a minute in D minor, low drums under a slow line.\n\nTurn on Sound and Music, then play Roar.\n\n${model(5, "T. rex", "sound")}` },
    { sender: "gpt", minutes: 9.4, text: `Game code. This drives the exported file in three.js: it loads the model, plays the right animation for what the player is doing, and moves the animal, since the clips walk in place.\n\n\`\`\`js\n${GAME_CODE}\n\`\`\`\n\nThe same file opens in Blender and Unreal as it is, and in Unity with its glTF package.` },
    { sender: "llama", minutes: 10.3, text: `What the buttons under the card save:\n\n${widget("trex-files", "table", 1, "T. rex: files", { columns: ["Button", "File", "Holds", "Opens in"], rows: [
      ["Export glTF", "t-rex.gltf", "Model, joints, hide, 7 animations", "Blender, Unreal, Unity, three.js"],
      ["Export OBJ", "t-rex.obj", "Model at rest", "Any 3D editor"],
      ["Export STL", "t-rex.stl", "Model at rest, one solid", "3D printing, CAD"],
      ["Save WAV", "roar.wav and five more", "Each sound, and the music loop", "Any engine or editor"],
      ["Export video", "t-rex.webm", "Every animation with sound, up to 4K", "Any player"],
    ], caption: "The island is scenery, so it stays out of the model files." })}` },
    { sender: "claude", minutes: 10.9, text: `That is the whole job: concept, blockout, sculpt, movement, hide, world, sound, code and files. The model card is pinned beside the chat. Under it is a box to ask for a change in your own words.\n\n${widget("trex-plan", "steps", 2, "T. rex: the plan", { steps: [
      { id: "concept", title: "Concept: size, stance, what it must do (Claude)", state: "done" },
      { id: "blockout", title: "3D blockout: boxes for size and stance (Gemini)", state: "done" },
      { id: "sculpt", title: "Sculpt and polygons: smooth solids, jointed (Grok)", state: "done" },
      { id: "move", title: "Movement: seven animations (Claude)", state: "done" },
      { id: "paint", title: "Hide, and a tropical island around it (Gemini)", state: "done" },
      { id: "sound", title: "Sound effects and music (DeepSeek)", state: "done" },
      { id: "code", title: "Game code that drives it (ChatGPT)", state: "done" },
      { id: "files", title: "Files for the engine, checked (Llama 3)", state: "done" },
    ] })}` },
    { sender: "human", minutes: 12, to: ["gemini"], text: TREX_CHANGE },
    { sender: "gemini", minutes: 12.6, text: `Same animal, same joints and movements, drawn as a cartoon: flat bands of light and a dark outline. Cartoon on the card switches between the two looks at any time.\n\n${model(6, "T. rex", "sound", { style: "cartoon" })}` },
  ];
}

/** The task board that goes with it: who took which step, and after which message it was done. */
export const TREX_TASKS: [string, string, number, number][] = [
  ["Concept", "claude", 2, 3],
  ["3D blockout", "gemini", 2, 4],
  ["Sculpt and polygons", "grok", 2, 5],
  ["Movement", "claude", 2, 6],
  ["Hide and island", "gemini", 2, 7],
  ["Sound and music", "deepseek", 2, 8],
  ["Game code", "gpt", 2, 9],
  ["Files for the engine", "llama", 2, 10],
];

/** A press of one of the pinned model card's own buttons, and how long to watch the result. */
export interface TourPress { press: string; seconds: number; say?: string; voice?: number }
/**
 * One beat of the demo as it plays by itself: what the caption says (the video's voice reads the
 * same words), which line of the script arrives, and which buttons are pressed afterwards.
 * `voice` is how long those words take to say, so the demo never runs ahead of them.
 */
export interface TourBeat { id: string; say: string; voice: number; line: number; type?: boolean; pin?: boolean; presses?: TourPress[]; point?: string[]; listen?: boolean }

export const TREX_INTRO = {
  title: "CONSILIUM",
  kicker: "A demo of what the app can do",
  lines: [
    "One prompt. Six AIs. A 3D T. rex for a video game, built in front of you from the first box to the final roar.",
    "Every feature you are about to see is real, built in, and yours to use today.",
    "Only the conversation is scripted, so the demo plays the same every time.",
  ],
  say: "This is Consilium: several A.I.s, working on one job, in one conversation. This is a demo of what the app can do. One prompt, and a 3D T. rex for a video game, built in front of you from the first box to the final roar. Every feature you are about to see is real, and built in. Only the conversation is scripted, so it plays the same every time.",
  voice: 24.3,
};

export const TREX_OUTRO = {
  title: "THAT WAS CONSILIUM",
  kicker: "Everything you saw is in the app today",
  lines: [
    "Several AIs in one conversation. Cards they draw from data. A 3D model you can turn, animate and hear. Real files at the end.",
    "Free and open source, for Windows, macOS and Linux.",
    "Download: github.com/Ag3nt47/consilium-ai",
    "Play this demo yourself: Settings, App and updates, Play the demo.",
  ],
  say: "That was Consilium. Several A.I.s in one conversation, cards they draw from data, a 3D model you can turn, animate and hear, and real files at the end. Everything you saw is in the app today. It is free and open source, for Windows, Mac and Linux. The download link is on screen, and you can play this demo yourself from Settings.",
  voice: 23.5,
};

export const TREX_TOUR: TourBeat[] = [
  { id: "prompt", line: 0, type: true, voice: 3.4, say: "It starts with one message, sent to the whole council." },
  { id: "plan", line: 1, voice: 5.9, say: "Claude splits the job into eight steps, one owner each, and posts the plan as a card." },
  { id: "concept", line: 2, voice: 4.7, say: "First, the concept: how big it is, how it stands, and what it has to do." },
  { id: "blockout", line: 3, pin: true, voice: 11, say: "Gemini blocks it out in twenty boxes. This is a live 3D card: you can turn it, zoom it, and pin it beside the chat, where it stays while the work goes on." },
  { id: "sculpt", line: 4, voice: 11.6, presses: [{ press: "Wireframe", seconds: 5.5 }, { press: "Wireframe", seconds: 1 }],
    say: "Grok sculpts it. The boxes become smooth solids, each one hung from the part it grows out of. Wireframe shows the polygons: about forty thousand triangles." },
  { id: "movement", line: 5, voice: 5.2, listen: true,
    presses: [
      { press: "Walk", seconds: 4.6, say: "It walks.", voice: 1.2 }, { press: "Run", seconds: 3.4, say: "It runs.", voice: 1.2 }, { press: "Sneak", seconds: 4.4, say: "It sneaks.", voice: 1.2 },
      { press: "Attack", seconds: 2.8, say: "It attacks.", voice: 1.2 }, { press: "Roar", seconds: 3.8, say: "It roars.", voice: 1.2 }, { press: "Eat", seconds: 4.4, say: "And it eats.", voice: 1.3 }, { press: "Idle", seconds: 1.2 },
    ],
    say: "Then movement. Seven animations, each only a handful of keys per joint." },
  { id: "paint", line: 6, voice: 8.7, presses: [{ press: "Turn", seconds: 10 }, { press: "Turn", seconds: 0.5 }],
    say: "Gemini gives it a hide, and a tropical island to stand on: sand, palms, sea, and a low sun that casts real shadows." },
  { id: "sound", line: 7, voice: 10.8, listen: true,
    presses: [
      { press: "Sound", seconds: 0.4 }, { press: "Roar", seconds: 4.2 }, { press: "Walk", seconds: 4.8 }, { press: "Attack", seconds: 2.8 }, { press: "Eat", seconds: 4.2 },
      { press: "Music", seconds: 4.5, say: "And a music loop to go under it.", voice: 2.4 }, { press: "Run", seconds: 4 }, { press: "Idle", seconds: 2 },
    ],
    say: "DeepSeek chooses the sound. Nothing is downloaded: each effect is a recipe of waves and noise that Consilium plays itself, timed to the footfalls." },
  { id: "code", line: 8, voice: 7.1, say: "ChatGPT writes the game code that loads the file, and picks the right animation for what the player does." },
  { id: "files", line: 9, voice: 13.3, point: ["Export glTF", "Export OBJ", "Export STL", "Export video"],
    say: "And these are real files. G L T F for Blender, Unreal and Unity. O B J and S T L. Every sound as a wave file. And a video of every animation, up to 4K." },
  { id: "done", line: 10, voice: 3.1, say: "Eight steps, six A.I.s, one conversation." },
  { id: "change", line: 11, type: true, voice: 3.1, say: "And any card can be changed, in your own words." },
  { id: "cartoon", line: 12, voice: 6.2, listen: true, presses: [{ press: "Walk", seconds: 4.8 }, { press: "Roar", seconds: 4.2 }, { press: "Idle", seconds: 2 }, { press: "Music", seconds: 0.4 }],
    say: "Same joints, same animations, same sounds, now drawn as a cartoon for the kids' build." },
];
