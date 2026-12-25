// The anime demo's script: one job, from a prompt to a finished short film with sound, exported as
// one video. The conversation is scripted so it plays the same every time. Every card in it is
// ordinary widget data (demo-anime.ts), checked and drawn by the app like any card an AI sends.
// Settings → App and updates → Play the anime demo plays it in the app (DemoDirector.tsx).
import { animeFilm, animeModels } from "./demo-anime.ts";
import type { DemoTour, ScriptLine, TourBeat, TourCard } from "./demo-tour.ts";

export const ANIME_TITLE = "A Star for the Lighthouse";
export const ANIME_PROMPT = "Make a short anime film, about a minute and a half, from nothing. An original story for all ages, with characters who feel something. Show me every step: story, characters, storyboard, sets, animation, look, sound and music. Then give me one video I can post.";
export const ANIME_CHANGE = "I love it. One change: give Pico the last line.";
const COUNCIL = ["gpt", "claude", "gemini", "grok", "deepseek", "llama"];

const fenced = (lang: string, value: unknown) => `\`\`\`${lang}\n${JSON.stringify(value)}\n\`\`\``;
const widget = (widget_id: string, type: string, version: number, title: string, data: unknown) =>
  fenced("widget", { widget_id, type, version, title, lifecycle_state: "ready", source_run_id: "anime", data });
const model = (who: keyof typeof animeModels, title: string) => widget(`anime-${who}`, "model", 1, title, animeModels[who]());

type Loose = Record<string, unknown>;
type Shot = Loose & { id: string; seconds: number; actors: Loose[]; camera: Loose };
export type FilmStageName = "storyboard" | "animatic" | "animation" | "look" | "sound";
const STAGES: FilmStageName[] = ["storyboard", "animatic", "animation", "look", "sound"];
/** Where keys `[[seconds, …], …]` end up, or the plain value itself. */
const last = (value: unknown) => (Array.isArray(value) && Array.isArray(value[0]) ? (value[value.length - 1] as number[]).slice(1) : value);
const settled = (value: unknown) => { const at = last(value); return Array.isArray(at) && at.length === 1 ? at[0] : at; };
const LAST_LINE = { at: 0.4, seconds: 3, who: "emi", text: "You remembered. You shine for someone." };
/**
 * The same film as it stood after each step: drawings of single moments, then the camera and the
 * timing, then the acting, then light and weather, then sound.
 */
export function filmAt(stage: FilmStageName) {
  const step = STAGES.indexOf(stage), film = animeFilm() as unknown as Loose & { cast: Loose[]; shots: Shot[] };
  const shots = film.shots.map((shot): Loose => {
    const { sounds, effects, light, scene, actors, camera, ...rest } = shot;
    const still = step < 1;
    const people = actors.map((actor): Loose => {
      const { glow, acts, ...place } = actor as Loose & { acts?: Loose[] };
      const list = (acts ?? []).map(({ face, look, ...act }) => (step < 2 ? act : { ...act, ...(face === undefined ? {} : { face }), ...(look === undefined ? {} : { look }) }));
      const held = step < 2 ? list.filter((act) => act.play !== undefined).slice(-1).map((act) => ({ ...act, at: 0, speed: 0, from: act.from ?? 0.4 })) : list;
      if (still) for (const field of ["at", "turn", "size"]) if (place[field] !== undefined) place[field] = settled(place[field]);
      return { ...place, acts: held, ...(step < 3 || glow === undefined ? {} : { glow }) };
    });
    return {
      ...rest, actors: people,
      camera: still ? { from: settled(camera.from), to: settled(camera.to), zoom: settled(camera.zoom) } : camera,
      ...(shot.id === "home" ? { say: [LAST_LINE] } : {}),
      ...(step < 3 ? {} : { scene, light, effects }), ...(step < 4 ? {} : { sounds }),
    };
  });
  return {
    style: "anime", sketch: step < 2, glow: step < 3 ? 0 : film.glow,
    cast: step < 4 ? film.cast.map(({ voice: _voice, ...member }) => member) : film.cast,
    shots, ...(step < 4 ? {} : { sounds: film.sounds, music: film.music }),
  };
}
const film = (stage: FilmStageName) => widget("anime-film", "film", STAGES.indexOf(stage) + 1, ANIME_TITLE, filmAt(stage));

const STEPS: [string, string][] = [
  ["story", "Story and beats (Claude)"], ["cast", "Characters: design, faces, movement (Gemini, Grok)"], ["sets", "Sets: the cove and the lamp room (Grok)"],
  ["board", "Storyboard (Claude)"], ["timing", "Animatic: camera and timing (Gemini)"], ["acting", "Animation: acting and faces (Claude)"],
  ["look", "Look: light, weather, effects (Gemini)"], ["sound", "Sound and music (DeepSeek)"], ["edit", "Edit, with your notes (ChatGPT)"], ["export", "One video to post (Llama 3)"],
];
const plan = (version: number, state: (index: number) => string) =>
  widget("anime-plan", "steps", version, "Short anime: the plan", { steps: STEPS.map(([id, title], index) => ({ id, title, state: state(index) })) });

export function animeScript(): ScriptLine[] {
  return [
    { sender: "human", minutes: 0.2, to: COUNCIL, text: ANIME_PROMPT },
    { sender: "claude", minutes: 0.7, text: `Plan: ten steps. Each character and each set is a 3D card of its own. The film is one more card that puts them together, shot by shot, and we post it again as a newer version after every step. You can stop us anywhere.\n\n${plan(1, (index) => (index === 0 ? "doing" : "todo"))}` },
    { sender: "claude", minutes: 1.6, text: `**A Star for the Lighthouse.** Emi keeps a lighthouse so that her brother Taku can sail home. One night she finds Pico, a small fallen star who has forgotten how to shine. A storm puts out the lamp while Taku is among the rocks.\n\nWhat it is about: you do not have to be big to be someone's light.\n\n${widget("anime-beats", "table", 1, "Story beats", { columns: ["Beat", "What happens", "Shots", "Seconds"], rows: [
      ["Beginning", "Emi keeps the light. A star falls. He has forgotten how to shine.", "1 to 7", 26],
      ["What is at stake", "Taku's lantern is out there, and he steers by her light.", "8 to 9", 7.2],
      ["The turn", "Lightning. The lamp dies. Taku is among the rocks.", "10 to 13", 12.2],
      ["The bottom", "Emi gives up. Pico thinks he is too small.", "14 to 15", 7],
      ["The choice", "\"You don't have to be big. Just be here.\" He leaps.", "16 to 19", 14.2],
      ["Ending", "Taku comes home. Pico remembers what shining is for.", "20 to 24", 19.2],
    ] })}\n\n${widget("anime-feeling", "chart", 1, "Hope, second by second", { kind: "area", x_label: "Seconds into the film", y_label: "Hope", series: [
      { name: "Emi", points: [[0, 6], [14, 7], [26, 8], [33, 7], [36, 3], [45, 1], [52, 3], [57, 7], [62, 9], [77, 10], [86, 10]] },
      { name: "Pico", points: [[8, 4], [18, 1], [26, 3], [36, 2], [49, 1], [57, 6], [60, 9], [77, 10], [86, 10]] },
    ] })}` },
    { sender: "gemini", minutes: 3, text: `Who they are, before what they look like.\n\n${widget("anime-people", "table", 1, "Characters", { columns: ["Name", "Wants", "Hides", "Moves"], rows: [
      ["Emi, 11", "To bring every boat home", "That she is afraid of the dark", "Quick. Runs everywhere, then stops dead"],
      ["Taku, 19", "To make her laugh", "How close he came to the rocks", "Big and loose. Waves with his whole arm"],
      ["Pico, a star", "To be of use", "That he thinks he is too small", "Droops from the tip. Stands up like a flame"],
    ] })}\n\nEmi: a raincoat you can find in a storm, hair like a lit match, and eyes that carry the film. Under the card are her thirteen expressions and her movements. Turn shows her from every side.\n\n${model("emi", "Emi")}` },
    { sender: "grok", minutes: 4.4, text: `Pico is a five-pointed star with a face, small enough to hold. His top point does his acting: it falls over when he is sad.\n\n${model("pico", "Pico")}\n\nTaku has her nose and freckles, twice the shoulders, and the calm colour to her warm one.\n\n${model("taku", "Taku")}` },
    { sender: "grok", minutes: 5.8, text: `Two sets and a boat. The cove: a lighthouse on layered rock, a beach, a pier, and the stones the boats fear, which the script calls the Teeth.\n\n${model("cove", "The cove")}\n\nThe lamp room: one lens, one lever, a stool and a blanket, because someone lives here.\n\n${model("lamproom", "The lamp room")}\n\n${model("boat", "Taku's boat")}` },
    { sender: "claude", minutes: 7, text: `Storyboard: twenty-four shots, 86 seconds, drawn in pencil from the real sets and characters. Press Storyboard to see them side by side, and any picture to go to that shot.\n\n${film("storyboard")}` },
    { sender: "gemini", minutes: 8.3, text: `Animatic. The camera moves and the cuts land where they will in the film. Still pencil, still held poses: this is where we find out whether the story is clear without any polish.\n\n${film("animatic")}` },
    { sender: "claude", minutes: 10, text: `Animation. Every shot has its acting: who moves, what they feel and where they look, second by second. Mouths follow the words of each line. Characters are redrawn fifteen times a second, as hand-drawn animation often is, while the camera stays smooth.\n\n${film("animation")}` },
    { sender: "gemini", minutes: 11.7, text: `The look. Lamplight is warm and the storm is cold, so you always know where home is. Hard shadows, ink lines, rain, lightning, speed lines, and one held black and white frame at the leap.\n\n${film("look")}` },
    { sender: "deepseek", minutes: 13.2, text: `Sound. Nothing is downloaded: sea, rain, thunder, bell, footsteps and the lamp are recipes of waves and noise that Consilium plays. Each character murmurs their lines at a pitch of their own, so you read the words and hear the voice.\n\nMusic: "One small light", written for these 86 seconds. A music box for Pico, low and thin when the lamp dies, the same tune whole again at the leap.\n\n${film("sound")}` },
    { sender: "gpt", minutes: 14.4, text: `The edit, shot by shot: is it clear, does it match across the cut, can the words be read in time, does it land on the beat?\n\n${widget("anime-check", "matrix", 1, "Edit check", { columns: ["Clear", "Continuity", "Readable", "On the beat"], rows: [
      { label: "Beginning, 1 to 7", cells: ["pass", "pass", "pass", "pass"] }, { label: "Stakes, 8 to 9", cells: ["pass", "pass", "pass", "none"] },
      { label: "The turn, 10 to 13", cells: ["pass", "pass", "pass", "pass"] }, { label: "The bottom, 14 to 15", cells: ["pass", "pass", "pass", "none"] },
      { label: "The choice, 16 to 19", cells: ["pass", "pass", "pass", "pass"] }, { label: "Ending, 20 to 24", cells: ["warn", "pass", "pass", "pass"] },
    ] })}\n\nOne question for you: Emi says the last line. Is it hers?` },
    { sender: "human", minutes: 16, to: ["claude"], text: ANIME_CHANGE },
    { sender: "claude", minutes: 16.4, text: `You're right, it is his. One line of one shot changes and the rest of the film stays as it is.\n\n${fenced("widget-edit", { widget_id: "anime-film", version: 6, set: { "data.shots[id=home].say": [{ at: 0.4, seconds: 3, who: "pico", text: "I remember now. You shine for someone." }] } })}` },
    { sender: "llama", minutes: 17.2, text: `What you can keep:\n\n${widget("anime-files", "table", 1, "Files", { columns: ["On the card", "File", "Holds"], rows: [
      ["Film, Export video", "a-star-for-the-lighthouse.webm", "The whole film with its sound, at 720p, 1080p or 4K"],
      ["Film, Export frame", "a-star-for-the-lighthouse-frame.png", "The moment you stopped at, for a thumbnail"],
      ["Emi, Taku or Pico, Export glTF", "emi.gltf", "The character with every movement, for Blender or a game"],
    ] })}` },
    { sender: "claude", minutes: 18, text: `All ten steps are done. Here is your film.\n\n${plan(2, () => "done")}` },
  ];
}

export const ANIME_TASKS: [string, string, number, number][] = [
  ["Story and beats", "claude", 2, 3],
  ["Emi", "gemini", 2, 4],
  ["Pico and Taku", "grok", 2, 5],
  ["Sets", "grok", 5, 6],
  ["Storyboard", "claude", 6, 7],
  ["Animatic", "gemini", 7, 8],
  ["Animation", "claude", 8, 9],
  ["Look", "gemini", 9, 10],
  ["Sound and music", "deepseek", 10, 11],
  ["Edit check", "gpt", 11, 12],
  ["Files", "llama", 12, 15],
];

export const ANIME_INTRO: TourCard = {
  title: "CONSILIUM",
  kicker: "One prompt. Six AIs. An anime film.",
  lines: [
    "Watch a council of AIs make a short film from nothing: story, characters, storyboard, animation, sound.",
    "The conversation is scripted, so it plays the same every time.",
    "The cards, the buttons and the video export are the app's own features, and yours to use.",
  ],
  say: "This is Consilium: several A.I.s, working together in one conversation. Today they make an anime film. One prompt, and a finished short, with a story, characters, animation and sound. The conversation you are about to see is scripted, so it plays the same every time. The cards, the buttons and the video export are the app's own.",
  voice: 20.6,
};

export const ANIME_OUTRO: TourCard = {
  title: "THAT WAS CONSILIUM",
  kicker: "From one prompt to one film",
  lines: [
    "The film is one card's own export: drawn, animated, scored and saved inside the app. No video model, no stock files.",
    "Free and open source, for Windows, macOS and Linux.",
    "Download: https://github.com/Ag3nt47/consilium-ai",
    "Play this demo yourself: Settings, App and updates, Play the anime demo.",
  ],
  say: "That film came out of one card. It was drawn, animated, scored and saved inside Consilium, with no video model and no stock files. Consilium is free and open source, for Windows, Mac and Linux. The link is on screen, and you can play this demo yourself, from Settings. What would your council make?",
  voice: 18.8,
};

export const ANIME_TOUR: TourBeat[] = [
  { id: "prompt", line: 0, type: true, voice: 5.2, say: "It starts with one message, to the whole council: make me a short anime film, from nothing." },
  { id: "plan", line: 1, voice: 3.2, say: "Claude splits the job into ten steps, each with an owner." },
  { id: "story", line: 2, pin: "anime-feeling", voice: 9.3, say: "First, the story. A girl who keeps a lighthouse, and a fallen star who has forgotten how to shine. This chart plots hope, second by second, for the two of them." },
  { id: "emi", line: 3, pin: "anime-emi", voice: 7.3, listen: true, say: "Then the people in it: what each one wants, and what each one hides. This is Emi. Gemini designed her as a live 3D card.",
    presses: [
      { press: "Turn", seconds: 5.4, say: "You can turn her around,", voice: 1.4 }, { press: "Turn", seconds: 0.2 },
      { press: "Joy", seconds: 1.5, say: "and try her expressions: joy, tears, determination.", voice: 3.4 }, { press: "Crying", seconds: 1.5 }, { press: "Determined", seconds: 1.4 },
      { press: "Run", seconds: 2.4, say: "And she runs everywhere.", voice: 1.5 },
    ] },
  { id: "pico", line: 4, pin: "anime-pico", voice: 4.3, listen: true, say: "Grok makes Pico, the star. The point on his head does most of his acting.",
    presses: [{ press: "Sad", seconds: 0.3 }, { press: "Droop", seconds: 2.2 }, { press: "Joy", seconds: 0.3 }, { press: "Dance", seconds: 2.2 }, { pin: "anime-taku", seconds: 0.2, say: "And Taku, Emi's brother, out in his boat.", voice: 2.5 }, { press: "Wave", seconds: 2.8 }] },
  { id: "sets", line: 5, pin: "anime-cove", voice: 3.1, listen: true, say: "Two sets. The cove, with its lighthouse and its rocks,", presses: [{ press: "Turn", seconds: 4.5 }, { pin: "anime-lamproom", seconds: 3.4, say: "and the lamp room at the top.", voice: 1.5 }] },
  { id: "board", line: 6, pin: "anime-film", voice: 9.1, say: "Now a new kind of card: a film. It takes those characters and sets, and cuts them into shots. The storyboard is twenty-four pictures, in pencil.", presses: [{ press: "Storyboard", seconds: 6 }] },
  { id: "animatic", line: 7, voice: 5.7, listen: true, say: "The animatic sets the timing. The camera moves, the cuts land, and the poses are still held.", presses: [{ press: "Storyboard", seconds: 0.2 }, { press: "2", seconds: 0.2 }, { press: "▶ Play", seconds: 7 }, { press: "❚❚ Pause", seconds: 0.2 }] },
  { id: "acting", line: 8, voice: 9.4, listen: true, say: "Then the acting: what each character does and feels, second by second. Mouths follow the words, and the drawings change on twos, like hand-drawn animation.", presses: [{ press: "5", seconds: 0.2 }, { press: "▶ Play", seconds: 8 }, { press: "❚❚ Pause", seconds: 0.2 }] },
  { id: "look", line: 9, voice: 6.5, listen: true, say: "The look comes next. Warm light means home, cold light means the storm. Then rain, lightning and ink.", presses: [{ press: "9", seconds: 0.2 }, { press: "▶ Play", seconds: 7.6 }, { press: "❚❚ Pause", seconds: 0.2 }] },
  { id: "sound", line: 10, voice: 10.4, listen: true, say: "DeepSeek writes the sound: the sea, the thunder, a murmur for each voice, and a score timed to the cuts. All of it is numbers that Consilium plays. No audio files.", presses: [{ press: "10", seconds: 0.2 }, { press: "▶ Play", seconds: 9.4 }, { press: "❚❚ Pause", seconds: 0.2 }] },
  { id: "edit", line: 11, voice: 4.8, say: "ChatGPT checks the edit, and has one question: whose line should be the last?" },
  { id: "change", line: 12, type: true, voice: 1.4, say: "That part is up to you." },
  { id: "changed", line: 13, voice: 3.3, listen: true, say: "So Claude changes one line in one shot, and nothing else.", presses: [{ press: "23", seconds: 0.2 }, { press: "▶ Play", seconds: 3.7 }, { press: "❚❚ Pause", seconds: 0.2 }] },
  { id: "files", line: 14, voice: 8.3, point: ["Export video", "Export frame"], say: "Export video turns the card into one file with sound, up to 4K. That file is what you will see next, exactly as the app saved it." },
  { id: "film", line: 15, voice: 2.1, listen: true, say: "Here it is: A Star for the Lighthouse.", presses: [{ press: "1", seconds: 0.2 }, { press: "▶ Play", seconds: 87.5, whole: true }] },
];

export const ANIME_DEMO: DemoTour = { title: ANIME_TITLE, workspace: "/projects/one-small-light", prompt: ANIME_PROMPT, script: animeScript, tasks: ANIME_TASKS, intro: ANIME_INTRO, outro: ANIME_OUTRO, tour: ANIME_TOUR };
