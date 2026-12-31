// The sound of a model card: effects and music made from the checked numbers in the widget
// (genui.mjs), with the browser's own audio engine. Nothing is loaded: there is no audio file and
// no address anywhere in a model. The same functions play a sound live, put it into a recorded
// video, and render it to a WAV file.
import { filmSounds } from "./film-plan.mjs";

export const SAMPLE_RATE = 44_100;

/** The pitch of a MIDI note in hertz: 69 is the A above middle C, 440 Hz. */
export const noteFrequency = (midi) => 440 * 2 ** ((midi - 69) / 12);

/** How long one loop of the music lasts, in seconds. */
export const musicSeconds = (music) => (music.beats * 60) / music.tempo;

/** One second of noise, the same every time, so a rendered file never differs from the last. */
export function noiseSamples(length = SAMPLE_RATE, seed = 0x2f6e2b1) {
  const out = new Float32Array(length);
  let state = seed >>> 0;
  for (let i = 0; i < length; i += 1) {
    // xorshift32
    state ^= state << 13; state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5; state >>>= 0;
    out[i] = (state / 0xffffffff) * 2 - 1;
  }
  return out;
}

const noiseBuffers = new WeakMap();
function noiseBuffer(context) {
  let buffer = noiseBuffers.get(context);
  if (!buffer) {
    buffer = context.createBuffer(1, context.sampleRate, context.sampleRate);
    buffer.getChannelData(0).set(noiseSamples(context.sampleRate));
    noiseBuffers.set(context, buffer);
  }
  return buffer;
}

/** A gain that fades in over `attack`, holds, and fades out over `release`, ending at `when + length`. */
function envelope(context, when, length, volume, attack, release) {
  const gain = context.createGain();
  const rise = Math.min(attack, length / 2);
  const fall = Math.min(release, length - rise);
  gain.gain.setValueAtTime(0, when);
  gain.gain.linearRampToValueAtTime(volume, when + Math.max(rise, 0.002));
  gain.gain.setValueAtTime(volume, when + Math.max(length - fall, rise + 0.002));
  gain.gain.linearRampToValueAtTime(0, when + length);
  return gain;
}

/** A gain that is loudest at once and dies away, as a struck bell or a plucked string does. */
function struck(context, when, length, volume) {
  const gain = context.createGain();
  gain.gain.setValueAtTime(0, when);
  gain.gain.linearRampToValueAtTime(volume, when + 0.006);
  gain.gain.exponentialRampToValueAtTime(Math.max(1e-5, volume * 0.012), when + Math.max(0.02, length - 0.01));
  gain.gain.linearRampToValueAtTime(0, when + length);
  return gain;
}

/** Schedules one sound effect to start at `when`. */
export function scheduleSound(context, out, sound, when, volume = 1) {
  for (const layer of sound.layers) {
    const start = when + layer.start;
    const end = start + layer.length;
    let source;
    if (layer.wave === "noise") {
      source = context.createBufferSource();
      source.buffer = noiseBuffer(context);
      source.loop = true;
      // Noise has no pitch of its own: `from` and `to` are how fast it is played, around 440.
      source.playbackRate.setValueAtTime(layer.from / 440, start);
      source.playbackRate.exponentialRampToValueAtTime(layer.to / 440, end);
    } else {
      source = context.createOscillator();
      source.type = layer.wave;
      source.frequency.setValueAtTime(layer.from, start);
      source.frequency.exponentialRampToValueAtTime(layer.to, end);
      if (layer.vibrato) {
        const wobble = context.createOscillator();
        const depth = context.createGain();
        wobble.frequency.value = layer.vibrato.rate;
        depth.gain.value = layer.vibrato.depth;
        wobble.connect(depth).connect(source.frequency);
        wobble.start(start);
        wobble.stop(end);
      }
    }
    let node = source;
    if (layer.filter) {
      const filter = context.createBiquadFilter();
      filter.type = layer.filter.type;
      if (layer.filter.narrow) filter.Q.value = layer.filter.narrow;
      filter.frequency.setValueAtTime(layer.filter.from, start);
      filter.frequency.exponentialRampToValueAtTime(layer.filter.to, end);
      node = node.connect(filter);
    }
    node.connect(envelope(context, start, layer.length, layer.volume * volume, layer.attack, layer.release)).connect(out);
    source.start(start);
    source.stop(end);
  }
}

/** The three drums, each a fixed small sound. */
const DRUM_SOUNDS = {
  kick: { layers: [{ wave: "sine", from: 150, to: 42, start: 0, length: 0.22, volume: 1, attack: 0.002, release: 0.16, filter: null, vibrato: null }] },
  snare: { layers: [
    { wave: "noise", from: 880, to: 620, start: 0, length: 0.16, volume: 0.7, attack: 0.001, release: 0.13, filter: { type: "highpass", from: 1400, to: 1400 }, vibrato: null },
    { wave: "triangle", from: 210, to: 150, start: 0, length: 0.09, volume: 0.5, attack: 0.001, release: 0.07, filter: null, vibrato: null },
  ] },
  hat: { layers: [{ wave: "noise", from: 1760, to: 1760, start: 0, length: 0.05, volume: 0.35, attack: 0.001, release: 0.04, filter: { type: "highpass", from: 6000, to: 6000 }, vibrato: null }] },
};

/** A room for the music to sound in: noise that dies away, the same every time. */
const rooms = new WeakMap();
function room(context) {
  let made = rooms.get(context);
  if (!made) {
    const length = Math.round(context.sampleRate * 2.4);
    made = context.createBuffer(2, length, context.sampleRate);
    for (const side of [0, 1]) {
      const samples = made.getChannelData(side), noise = noiseSamples(length, 0x51f15e5 + side * 7919);
      let soft = 0;
      for (let i = 0; i < length; i += 1) {
        const at = i / length;
        // Later echoes are duller, as they are in a real room.
        soft += (noise[i] - soft) * (0.5 - 0.42 * at);
        samples[i] = soft * (1 - at) ** 2.6;
      }
    }
    rooms.set(context, made);
  }
  return made;
}

/**
 * Schedules one loop of the music to start at `when`; says when that loop ends. `from` leaves
 * out what comes before that many seconds of it, for a film that is started partway.
 */
export function scheduleMusic(context, out, music, when, volume = 1, from = 0) {
  const beat = 60 / music.tempo;
  let voices = out;
  if (music.echo) {
    const wet = context.createGain(), hall = context.createConvolver();
    voices = context.createGain();
    hall.buffer = room(context);
    wet.gain.value = music.echo;
    voices.connect(out);
    voices.connect(hall).connect(wet).connect(out);
  }
  for (const track of music.tracks) {
    const level = track.volume * music.volume * volume;
    for (const note of track.notes) {
      if (note.beat >= music.beats) continue;
      const start = when + note.beat * beat;
      if (from && note.beat * beat < from - 0.02) continue;
      if (Object.hasOwn(DRUM_SOUNDS, track.wave)) {
        scheduleSound(context, voices, DRUM_SOUNDS[track.wave], start, level);
        continue;
      }
      const length = Math.max(0.03, Math.min(note.beats, music.beats - note.beat) * beat);
      const voice = context.createOscillator();
      voice.type = track.wave;
      voice.frequency.value = noteFrequency(note.midi);
      // A struck or plucked note is loudest at once and dies away over its length; any other is held.
      voice.connect(track.pluck ? struck(context, start, length, level) : envelope(context, start, length, level, track.attack ?? 0.01, Math.min(track.release ?? 0.08, length * 0.7))).connect(voices);
      voice.start(start);
      voice.stop(start + length);
    }
  }
  return when + musicSeconds(music);
}

/** 16-bit WAV bytes from one or two channels of samples between -1 and 1. */
export function encodeWav(channels, sampleRate = SAMPLE_RATE) {
  const frames = channels[0].length;
  const bytes = new Uint8Array(44 + frames * channels.length * 2);
  const view = new DataView(bytes.buffer);
  const text = (at, value) => { for (let i = 0; i < value.length; i += 1) view.setUint8(at + i, value.charCodeAt(i)); };
  text(0, "RIFF");
  view.setUint32(4, bytes.length - 8, true);
  text(8, "WAVE");
  text(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, channels.length, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * channels.length * 2, true);
  view.setUint16(32, channels.length * 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, frames * channels.length * 2, true);
  let at = 44;
  for (let frame = 0; frame < frames; frame += 1) {
    for (const channel of channels) {
      const sample = Math.max(-1, Math.min(1, channel[frame]));
      view.setInt16(at, Math.round(sample * 32767), true);
      at += 2;
    }
  }
  return bytes;
}

/** Renders `seconds` of whatever `schedule(context, out)` plays, as WAV bytes. Needs a browser. */
export async function renderWav(seconds, schedule) {
  const context = new OfflineAudioContext(2, Math.ceil(SAMPLE_RATE * seconds), SAMPLE_RATE);
  schedule(context, context.destination);
  const buffer = await context.startRendering();
  return encodeWav([buffer.getChannelData(0), buffer.getChannelData(1)], SAMPLE_RATE);
}

/** One sound effect as a WAV file's bytes. */
export const soundWav = (sound) => renderWav(sound.duration + 0.05, (context, out) => scheduleSound(context, out, sound, 0));

/** One loop of the music as a WAV file's bytes. */
export const musicWav = (music) => renderWav(musicSeconds(music), (context, out) => { scheduleMusic(context, out, music, 0); });

/**
 * The sound events of a clip that fall between two moments of its playback. `from` and `to` are
 * seconds since the clip started; a looping clip fires its events again each time round.
 */
export function eventsBetween(clip, from, to) {
  if (!clip.events.length || to <= from) return [];
  const out = [];
  if (!clip.loop) {
    for (const event of clip.events) if (event.at >= from && event.at < to) out.push({ sound: event.sound, at: event.at });
    return out;
  }
  for (let turn = Math.floor(from / clip.duration); turn * clip.duration < to; turn += 1) {
    for (const event of clip.events) {
      const at = turn * clip.duration + event.at;
      if (at >= from && at < to) out.push({ sound: event.sound, at });
    }
  }
  return out;
}

/**
 * Everything a film sounds like, from `from` seconds into it: every effect and murmur at its
 * moment, and the music under them until the last shot ends. All of it goes through one gentle
 * limiter, so a clap of thunder over the music does not break up.
 */
export function scheduleFilm(context, out, film, when, from = 0) {
  const limit = context.createDynamicsCompressor(), line = context.createGain(), level = context.createGain();
  Object.assign(limit.threshold, { value: -9 });
  Object.assign(limit.ratio, { value: 6 });
  Object.assign(limit.knee, { value: 6 });
  Object.assign(limit.attack, { value: 0.004 });
  Object.assign(limit.release, { value: 0.18 });
  // The limiter raises what it lets through; this takes it back down, so nothing reaches full scale.
  level.gain.value = 0.72;
  line.connect(limit).connect(level).connect(out);
  // What began a moment before is left out: half a sound started late is worse than none.
  for (const cue of filmSounds(film)) if (cue.at >= from - 0.02) scheduleSound(context, line, cue.sound, when + Math.max(0, cue.at - from), cue.volume);
  if (!film.music) return;
  const loop = musicSeconds(film.music);
  for (let at = 0; at < film.seconds; at += loop) if (at + loop > from) scheduleMusic(context, line, film.music, when + at - from, 1, Math.max(0, from - at));
}
