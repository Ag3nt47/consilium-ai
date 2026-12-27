// What a film is doing at any moment, worked out from its checked data (genui.mjs) alone: which
// shot, how far each movement has come, who blinks, what shape a speaking mouth has, and every
// sound with its time. No drawing and no page here, so a film can be scrubbed, played and saved
// frame by frame and is the same each time.

const clamp = (value, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const settle = (t) => t * t * (3 - 2 * t);
/** Drawn "on twos": a new drawing of the characters every second frame of thirty, as hand-drawn animation does. */
export const TWOS = 15;

/** The shot at a moment of the film, when it began, and the time within it. The last shot holds after the end. */
export function shotAt(film, time) {
  let start = 0;
  for (const [index, shot] of film.shots.entries()) {
    if (time < start + shot.seconds - 1e-6 || index === film.shots.length - 1) return { index, shot, start, at: clamp(time - start, 0, shot.seconds) };
    start += shot.seconds;
  }
  return null;
}

/** When each shot starts. */
export function shotStarts(film) {
  let at = 0;
  return film.shots.map((shot) => { const start = at; at += shot.seconds; return start; });
}

/** The value of keys `[seconds, ...value]` at a moment: evenly from one to the next, or eased. */
export function valueAt(keys, at, ease = false) {
  if (at <= keys[0][0]) return keys[0].slice(1);
  for (let index = 1; index < keys.length; index += 1) {
    const to = keys[index];
    if (at > to[0]) continue;
    const from = keys[index - 1], share = (at - from[0]) / (to[0] - from[0]), t = ease ? settle(share) : share;
    return from.slice(1).map((value, n) => value + (to[n + 1] - value) * t);
  }
  return keys[keys.length - 1].slice(1);
}

const BLEND = 0.2;
const CHANGE = 0.14;
/** What an actor's list of acts comes to at a moment: the movements being blended, the mood it is changing from and to, and where it looks. */
export function actingAt(actor, at) {
  let play = null, before = null, face = null, was = null, look = [0, 0], from = [0, 0], turned = -9, shut = false;
  for (const act of actor.acts) {
    if (act.at > at + 1e-6) break;
    if (act.play !== null) { before = play; play = act; }
    if (act.face !== null) { was = face; face = act; }
    if (act.look !== null) { from = look; look = act.look; turned = act.at; }
    shut = act.shut;
  }
  const clip = (act) => ({ play: act.play, time: act.from + (at - act.at) * act.speed });
  const share = play && before ? settle(clamp((at - play.at) / BLEND)) : 1;
  const glance = clamp((at - turned) / 0.1);
  return {
    clips: play ? [...(before && share < 1 ? [{ ...clip(before), weight: 1 - share }] : []), { ...clip(play), weight: share }] : [],
    mood: face?.face ?? "neutral", was: was?.face ?? face?.face ?? "neutral", mix: face && was ? clamp((at - face.at) / CHANGE) : 1,
    look: look.map((value, n) => from[n] + (value - from[n]) * glance), shut,
  };
}

const scatter = (n) => { const x = Math.sin(n * 12.9898) * 43758.5453; return x - Math.floor(x); };
/** How shut a blinking eye is. Every few seconds, at times of its own for each character. */
export function blinkAt(seed, time) {
  const every = 3.1, turn = Math.floor(time / every);
  const from = turn * every + 0.5 + scatter(seed * 7.3 + turn * 1.9) * (every - 1);
  const into = time - from;
  if (into < 0 || into > 0.2) return 0;
  return into < 0.067 ? 0.6 : into < 0.134 ? 1 : 0.5;
}

/** A line as the syllables it is said in, each with the shape of its vowel. */
export function syllables(text) {
  const out = [];
  for (const word of String(text).toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").match(/[a-z']+|[.,!?;:…—-]+|[^\s\x00-\x7f]/g) ?? []) {
    if (/^[.,!?;:…—-]/.test(word)) { if (out.length) out.push({ shape: "m", rest: true }); continue; }
    // A last "e" is silent, and a "y" before a vowel is not one: "lighthouse", "you".
    const vowel = /[aeiou][aeiouy]*|y(?![aeiou])/g;
    const vowels = word.replace(/([a-z])e$/, "$1").match(vowel) ?? word.match(vowel) ?? [""];
    for (const sound of vowels) out.push({ shape: ({ a: "a", e: "e", i: "i", o: "o", u: "u", y: "i" })[sound[0]] ?? "a", rest: false });
  }
  while (out.length && out[out.length - 1].rest) out.pop();
  return out;
}

const PACE = 0.16;
/** When each syllable of a line is said, in seconds from the line's start. Said a little faster when the line is short of time. */
export function spokenAt(say) {
  const list = syllables(say.text);
  const pace = Math.min(PACE, (say.seconds * 0.9) / Math.max(1, list.length));
  return list.map((syllable, index) => ({ ...syllable, at: index * pace, length: pace }));
}
/** The shape of a character's mouth at a moment of a shot, or "" when it is not speaking. */
export function mouthAt(shot, who, at) {
  for (const say of shot.say) {
    if (say.who !== who || say.quiet || at < say.at || at >= say.at + say.seconds) continue;
    const now = spokenAt(say).find((syllable) => at - say.at >= syllable.at && at - say.at < syllable.at + syllable.length);
    if (!now) return "";
    // Closed for the last third of each syllable, so the mouth is seen to move.
    return now.rest || at - say.at - now.at > now.length * 0.68 ? "m" : now.shape;
  }
  return "";
}

/** The two resonances that make each vowel sound like itself. */
const VOWELS = { a: [820, 1250], e: [500, 1900], i: [330, 2300], o: [480, 900], u: [350, 760], m: [250, 900] };
/**
 * A character's murmur for one syllable: not words, only the pitch and the vowel, so a line has a
 * voice of its own without a voice actor. A high voice, above 500, rings like a small bell.
 */
export function murmur(voice, shape, bend, length) {
  const from = voice * bend, to = from * 0.94;
  if (voice > 500) {
    return { layers: [
      { wave: "sine", from: from * 1.06, to, start: 0, length: length + 0.1, volume: 0.2, attack: 0.006, release: length, filter: null, vibrato: null },
      { wave: "triangle", from: from * 2, to: to * 2, start: 0, length: length + 0.04, volume: 0.05, attack: 0.004, release: length, filter: null, vibrato: null },
    ] };
  }
  const [low, high] = VOWELS[shape];
  const layer = (at, narrow, volume) => ({ wave: "sawtooth", from, to, start: 0, length: length * 0.95, volume, attack: 0.018, release: length * 0.45, filter: { type: "bandpass", from: at, to: at * 0.96, narrow }, vibrato: { rate: 5.5, depth: voice * 0.012 } });
  return { layers: [layer(low, 5, 0.34), layer(high, 8, 0.2), { wave: "sine", from, to, start: 0, length: length * 0.95, volume: 0.09, attack: 0.02, release: length * 0.4, filter: null, vibrato: null }] };
}

/** Every sound of the film in order: `at` is seconds from its start, `sound` holds the layers to play. */
export function filmSounds(film) {
  const known = new Map(film.sounds.map((sound) => [sound.id, sound]));
  const voices = new Map(film.cast.map((member) => [member.id, member.voice]));
  const out = [];
  shotStarts(film).forEach((start, index) => {
    const shot = film.shots[index];
    for (const cue of shot.sounds) out.push({ at: start + cue.at, name: cue.sound, volume: cue.volume, sound: known.get(cue.sound) });
    for (const say of shot.say) {
      const voice = say.who === null || say.quiet ? null : voices.get(say.who);
      if (!voice) continue;
      const list = spokenAt(say), asks = say.text.trim().endsWith("?"), calls = say.text.trim().endsWith("!");
      list.forEach((syllable, n) => {
        if (syllable.rest) return;
        const along = n / Math.max(1, list.length - 1);
        const bend = 1.08 - 0.16 * along + (asks && along > 0.7 ? 0.32 * (along - 0.7) / 0.3 : 0) + (calls ? 0.12 : 0) + 0.09 * (scatter(n * 3.7 + say.text.length) - 0.5);
        out.push({ at: start + say.at + syllable.at, name: `voice:${say.who}`, volume: calls ? 1.5 : 1.25, sound: murmur(voice, syllable.shape, bend, syllable.length) });
      });
    }
  });
  return out.sort((a, b) => a.at - b.at);
}
