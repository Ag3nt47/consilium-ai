// The sound of an anime card: its effects and its music cues, made from the card's own data, and
// the recordings the person chose for the spoken lines, in front of both.
import { musicSeconds, scheduleMusic, scheduleSound } from "./model-audio.mjs";
import { shotStarts } from "./film-plan.mjs";

/** The spoken lines of a film in order, each with its time in the film. */
export function filmLines(film) {
  const starts = shotStarts(film);
  return film.shots.flatMap((shot, index) => shot.say.map((say) => ({ ...say, start: starts[index] + say.at })));
}

/** Which chosen file belongs to which line: the file named after the line's id, whatever its ending and case. */
export function matchVoices(names, lines) {
  const ids = new Map(lines.map((line) => [line.id.toLowerCase(), line.id])), files = new Map(), unknown = [];
  names.forEach((name, index) => { const id = ids.get(name.replace(/\.[^.]*$/, "").toLowerCase()); if (id) files.set(id, index); else unknown.push(name); });
  return { files, unknown };
}

/** How loud a recording is, thirty times a second and from 0 to 1, for the mouth to follow. */
export function loudness(samples, rate, per = 30) {
  const size = Math.max(1, Math.round(rate / per)), loud = [];
  for (let at = 0; at < samples.length; at += size) {
    const end = Math.min(samples.length, at + size);
    let sum = 0;
    for (let index = at; index < end; index += 1) sum += samples[index] ** 2;
    loud.push(Math.sqrt(sum / (end - at)));
  }
  const top = loud.reduce((most, each) => Math.max(most, each), 0) || 1;
  return loud.map((each) => each / top);
}

/** The stretches in which someone speaks, joined where the pause between two is too short to notice. */
export function spoken(lines, voices, pause = 0.45) {
  const out = [];
  for (const line of [...lines].sort((a, b) => a.start - b.start)) {
    const voice = voices.get(line.id);
    if (!voice) continue;
    const last = out[out.length - 1], end = line.start + voice.seconds;
    if (last && line.start - last[1] < pause) last[1] = Math.max(last[1], end); else out.push([line.start, end]);
  }
  return out;
}

/** Puts the whole film on the board from the moment `from`. `voices` maps a line's id to `{ buffer, seconds }`. */
export function scheduleAnime(context, out, film, voices, when, from = 0) {
  const limit = context.createDynamicsCompressor(), line = context.createGain(), bed = context.createGain(), level = context.createGain();
  Object.assign(limit.threshold, { value: -9 }); Object.assign(limit.ratio, { value: 6 }); Object.assign(limit.knee, { value: 6 });
  Object.assign(limit.attack, { value: 0.004 }); Object.assign(limit.release, { value: 0.18 });
  level.gain.value = 0.72; bed.gain.value = 0.75;
  bed.connect(line); line.connect(limit).connect(level).connect(out);
  const on = (time) => when + Math.max(0, time - from), lines = filmLines(film);
  // The music steps back while someone speaks and returns after.
  for (const [start, end] of spoken(lines, voices)) {
    if (end <= from) continue;
    bed.gain.setValueAtTime(start <= from ? 0.32 : 0.75, on(start - 0.08)); bed.gain.linearRampToValueAtTime(0.32, on(start) + 0.02);
    bed.gain.setValueAtTime(0.32, on(end)); bed.gain.linearRampToValueAtTime(0.75, on(end) + 0.3);
  }
  const starts = shotStarts(film), sounds = new Map(film.sounds.map((sound) => [sound.id, sound])), songs = new Map(film.songs.map((song) => [song.id, song]));
  film.shots.forEach((shot, index) => { for (const cue of shot.sounds) { const at = starts[index] + cue.at; if (at >= from - 0.02) scheduleSound(context, bed, sounds.get(cue.sound), on(at), cue.volume * 0.7); } });
  for (const cue of film.music) {
    if (cue.to <= from) continue;
    const song = songs.get(cue.song), loop = musicSeconds(song), gain = context.createGain();
    gain.gain.setValueAtTime(cue.volume, on(cue.from)); gain.gain.setValueAtTime(cue.volume, on(Math.max(cue.from, cue.to - 0.06))); gain.gain.linearRampToValueAtTime(0, on(cue.to) + 0.001);
    gain.connect(bed);
    for (let at = cue.from; at < cue.to; at += loop) if (at + loop > from) scheduleMusic(context, gain, song, on(at), 1, Math.max(0, from - at));
  }
  for (const said of lines) {
    const voice = voices.get(said.id);
    if (!voice || said.start + voice.seconds <= from) continue;
    const source = context.createBufferSource();
    source.buffer = voice.buffer; source.connect(line);
    source.start(on(said.start), Math.max(0, from - said.start));
  }
}
