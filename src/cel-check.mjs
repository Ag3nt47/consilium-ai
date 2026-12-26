// The checks for the two hand-drawn card types: `drawings`, a sheet of characters, places or
// lettering, and `anime`, a film that plays those sheets. Everything in them is numbers, names
// and colours. A path may only move, draw lines and draw curves, so nothing in it can be run.
const PATH = /^M[MLCQZ\d\s.,-]*$/;
const BLENDS = ["multiply", "screen", "overlay", "soft-light", "lighter"];
const TIMINGS = ["even", "soft", "out", "in", "hold", "pop"];
const FAR = 20_000;
const MAX = { colours: 120, drawings: 40, parts: 40, cels: 24, shapes: 260, all: 4000, path: 12_000, shots: 80, layers: 24, seconds: 300, says: 8, songs: 8, cues: 48 };

const NEEDS = { M: 2, L: 2, C: 6, Q: 4, Z: 0 };
/** Whether every command of a path has the numbers it needs. One bad number and the canvas refuses the whole drawing. */
function drawable(d) {
  if (typeof d !== "string" || d.length > MAX.path || !PATH.test(d)) return false;
  for (const [, command, rest] of d.matchAll(/([MLCQZ])([^MLCQZ]*)/g)) {
    const numbers = rest.trim() ? rest.trim().split(/\s*,\s*|\s+/) : [], needs = NEEDS[command];
    if (needs ? !numbers.length || numbers.length % needs : numbers.length) return false;
    if (!numbers.every((each) => /^-?(\d+\.?\d*|\.\d+)$/.test(each) && Math.abs(Number(each)) <= FAR)) return false;
  }
  return true;
}

/** `kit` is genui.mjs's own small readers, so both files read a number, a name and a colour the same way. */
export function celChecks(kit) {
  const { isObject, line, number, within, hex, bad, ID, idList, soundEffects, music, effects: EFFECTS } = kit;
  const pair = (value) => (Array.isArray(value) && value.length === 2 && value.every((n) => number(n) !== null && Math.abs(n) <= FAR) ? [...value] : null);

  function gradient(value) {
    const from = pair(value.from), to = value.to === undefined ? null : pair(value.to), radius = value.radius === undefined ? 0 : within(value.radius, 0.01, 10, 1);
    if (!from || (value.to !== undefined && !to) || !Array.isArray(value.stops) || value.stops.length < 2 || value.stops.length > 8) return null;
    const stops = [];
    for (const stop of value.stops) {
      const at = Array.isArray(stop) ? number(stop[0]) : null, colour = Array.isArray(stop) ? hex(stop[1]) : "";
      if (at === null || at < 0 || at > 1 || !colour) return null;
      stops.push(stop[2] === undefined ? [at, colour] : [at, colour, within(stop[2], 0, 1, 1)]);
    }
    return { from, ...(to ? { to } : {}), ...(radius ? { radius } : {}), stops };
  }

  function drawings(data) {
    if (!isObject(data.palette)) return bad("Drawings need a `palette`: colour names and their colours.");
    const names = Object.entries(data.palette);
    if (!names.length || names.length > MAX.colours) return bad(`A palette holds 1 to ${MAX.colours} colours.`);
    // Without a prototype, a colour cannot be named after something every object already has.
    const palette = Object.create(null);
    for (const [name, value] of names) {
      const colour = isObject(value) ? gradient(value) : hex(value);
      if (!ID.test(name) || !colour) return bad(`The palette's "${line(name, 40)}" needs to be a colour like "#d2462d", or a gradient with \`from\`, \`to\` or \`radius\`, and 2 to 8 \`stops\`.`);
      palette[name] = colour;
    }
    const known = (value) => (typeof value === "string" ? (palette[value] !== undefined ? value : hex(value)) : "");
    let count = 0, wrong = "";
    const shape = (raw, where, deep) => {
      count += 1;
      if (!isObject(raw) || count > MAX.all) { wrong ||= count > MAX.all ? `One card of drawings holds at most ${MAX.all} shapes.` : `${where} has a shape that is not an object.`; return null; }
      const out = { fill: "", ink: "", width: within(raw.width, 0.5, 80, 5), taper: within(raw.taper, 0, 1, 0), alpha: within(raw.alpha, 0, 1, 1), blend: BLENDS.includes(raw.blend) ? raw.blend : "", rims: [], inside: [] };
      for (const role of ["fill", "ink"]) if (raw[role] !== undefined) { out[role] = known(raw[role]); if (!out[role]) { wrong ||= `${where} uses a colour that is not in the palette: "${line(raw[role], 40)}".`; return null; } }
      if (raw.soft !== undefined) {
        const s = isObject(raw.soft) ? raw.soft : {}, at = pair([s.x, s.y]), rx = number(s.rx), ry = number(s.ry);
        if (!at || !(rx > 0 && rx <= FAR) || !(ry > 0 && ry <= FAR) || !out.fill || typeof palette[out.fill] === "object") { wrong ||= `${where} has a soft dab that needs x, y, rx, ry and a plain colour.`; return null; }
        return { ...out, soft: { x: at[0], y: at[1], rx, ry, turn: within(s.turn, -360, 360, 0) } };
      }
      if (!drawable(raw.d) || (!out.fill && !out.ink)) { wrong ||= `${where} needs a path \`d\` of M, L, C, Q and Z, each with all its numbers parted by spaces or commas, and a \`fill\` or an \`ink\`.`; return null; }
      out.d = raw.d;
      for (const rim of Array.isArray(raw.rims) ? raw.rims.slice(0, 3) : []) { const ink = known(rim?.ink), width = number(rim?.width); if (ink && width > 0 && width <= 200) out.rims.push({ ink, width }); }
      if (Array.isArray(raw.inside) && deep < 3) for (const each of raw.inside) { const made = shape(each, where, deep + 1); if (!made) return null; out.inside.push(made); }
      return out;
    };
    const shapesOf = (value, where) => {
      if (!Array.isArray(value) || value.length > MAX.shapes) { wrong ||= `${where} needs a list of at most ${MAX.shapes} shapes.`; return null; }
      const list = value.map((each) => shape(each, where, 0));
      return list.includes(null) ? null : list;
    };
    const list = idList(data.drawings, MAX.drawings, "drawing", (raw, id) => {
      const seen = new Set();
      const parts = idList(raw.parts, MAX.parts, "part", (each, name) => {
        const where = `Drawing "${id}", part "${name}"`, parent = each.parent === undefined ? null : line(each.parent, 64);
        if (parent !== null && !seen.has(parent)) return `${where} is joined to a part that does not come before it: "${parent}".`;
        seen.add(name);
        const pivot = each.pivot === undefined ? [0, 0] : pair(each.pivot);
        if (!pivot) return `${where} has a pivot that is not [x, y].`;
        const s = isObject(each.sway) ? each.sway : null;
        const sway = s ? { degrees: within(s.degrees, -45, 45, 1), seconds: within(s.seconds, 0.1, 60, 2), phase: within(s.phase, -10, 10, 0) } : null;
        if (each.cels === undefined) { const shapes = shapesOf(each.shapes, where); return shapes ? { id: name, parent, pivot, sway, shapes, cels: null, shows: "" } : wrong; }
        const pictures = isObject(each.cels) ? Object.entries(each.cels) : [];
        if (!pictures.length || pictures.length > MAX.cels) return `${where} needs 1 to ${MAX.cels} cels.`;
        const cels = Object.create(null);
        for (const [cel, value] of pictures) { if (!ID.test(cel)) return `${where} has a cel without a short name.`; const shapes = shapesOf(value, `${where}, cel "${cel}"`); if (!shapes) return wrong; cels[cel] = shapes; }
        const shows = line(each.shows, 64) || pictures[0][0];
        return cels[shows] ? { id: name, parent, pivot, sway, shapes: null, cels, shows } : `${where} shows a cel it does not have: "${shows}".`;
      });
      if (!parts.ok) return parts.error;
      const box = Array.isArray(raw.box) && raw.box.length === 4 && raw.box.every((n) => number(n) !== null && Math.abs(n) <= FAR) && raw.box[2] > 0 && raw.box[3] > 0 ? [...raw.box] : [0, 0, 1920, 1080];
      const origin = raw.origin === undefined ? [box[0] + box[2] / 2, box[1] + box[3] / 2] : pair(raw.origin);
      return origin ? { id, name: line(raw.name, 60) || id, note: line(raw.note, 200), box, origin, parts: parts.list } : `Drawing "${id}" has an origin that is not [x, y].`;
    });
    if (!list.ok) return list;
    return { ok: true, data: { note: line(data.note, 240), paper: hex(data.paper) || "#d9dde6", palette, drawings: list.list } };
  }

  /** Keys of `[seconds, ...numbers]` in order of time; missing numbers at the end take their usual value. */
  function keysOf(value, usual, low = -FAR, high = FAR) {
    if (!Array.isArray(value) || !value.length || value.length > 40) return null;
    const out = [];
    for (const key of value) {
      if (!Array.isArray(key) || key.length < 2 || key.length > usual.length + 1 || key.some((n) => number(n) === null || n < low || n > high) || key[0] < 0 || (out.length && key[0] <= out[out.length - 1][0])) return null;
      out.push([key[0], ...usual.map((n, i) => key[i + 1] ?? n)]);
    }
    return out;
  }
  const timing = (value) => (TIMINGS.includes(value) ? value : "soft");

  function anime(data) {
    const sounds = soundEffects(data.sounds);
    if (!sounds.ok) return sounds;
    const heard = new Set(sounds.list.map((sound) => sound.id));
    const songs = data.songs === undefined ? { ok: true, list: [] } : idList(data.songs, MAX.songs, "song", (raw, id) => { const made = music(raw); return made.ok ? { id, ...made.music } : made.error; });
    if (!songs.ok) return songs;
    const sheets = idList(data.sheets, 16, "sheet", (raw, id) => { const widget = line(raw.widget ?? raw.id, 80); return ID.test(widget) ? { id, widget } : `Sheet "${id}" needs \`widget\`: the \`widget_id\` of a card of drawings in this conversation.`; });
    if (!sheets.ok) return sheets;
    const known = new Set(sheets.list.map((sheet) => sheet.id)), lines = new Set();
    let total = 0;
    const shots = idList(data.shots, MAX.shots, "shot", (raw, id) => {
      const seconds = number(raw.seconds), where = `Shot "${id}"`;
      if (seconds === null || seconds < 0.2 || seconds > 60) return `${where} needs its length in \`seconds\`, from 0.2 to 60.`;
      total += seconds;
      const inside = (value) => { const at = number(value); return at !== null && at >= 0 && at <= seconds + 1e-6 ? at : null; };
      const layers = raw.layers === undefined ? { ok: true, list: [] } : idList(raw.layers, MAX.layers, "layer", (each, name) => {
        const here = `${where}, layer "${name}"`, sheet = line(each.sheet, 64), drawing = line(each.drawing, 64), keys = keysOf(each.keys, [0, 0, 1, 0, 1, 1]);
        if (!known.has(sheet) || !ID.test(drawing)) return `${here} needs a \`sheet\` of this film and one of its drawings.`;
        if (!keys) return `${here} needs \`keys\`: 1 to 40 of [seconds, x, y, size, turn, alpha, stretch] in order.`;
        const cels = [];
        for (const cel of Array.isArray(each.cels) ? each.cels.slice(0, 60) : []) { const at = Array.isArray(cel) ? number(cel[0]) : null; if (at === null || at < 0 || !ID.test(line(cel[1], 64)) || !ID.test(line(cel[2], 64))) return `${here} has a cel change that is not [seconds, part, cel].`; cels.push([at, line(cel[1], 64), line(cel[2], 64)]); }
        cels.sort((a, b) => a[0] - b[0]);
        const moves = Object.create(null);
        for (const [part, move] of isObject(each.moves) ? Object.entries(each.moves).slice(0, 24) : []) { const made = isObject(move) ? keysOf(move.keys, [0, 0, 0, 1, 1]) : null; if (!ID.test(part) || !made) return `${here} moves "${line(part, 40)}" without keys of [seconds, x, y, turn, wide, high].`; moves[part] = { keys: made, timing: timing(move.timing) }; }
        const blink = isObject(each.blink) && ID.test(line(each.blink.part, 64)) ? { part: line(each.blink.part, 64), cel: line(each.blink.cel, 64), every: within(each.blink.every, 0.5, 30, 3), offset: within(each.blink.offset, 0, 30, 0) } : null;
        const mouths = isObject(each.talk) && Array.isArray(each.talk.cels) && each.talk.cels.length === 3 ? each.talk.cels.map((cel) => line(cel, 64)) : null;
        const origin = each.origin === undefined ? null : pair(each.origin);
        if (each.origin !== undefined && !origin) return `${here} has an origin that is not [x, y].`;
        return { id: name, sheet, drawing, origin, from: within(each.from, 0, 60, 0), until: within(each.until, 0, 99, 99), depth: each.depth === null ? null : within(each.depth, 0, 3, 1), flip: each.flip === -1 ? -1 : 1, smooth: each.smooth === true, over: each.over === true, blend: BLENDS.includes(each.blend) ? each.blend : "", wind: within(each.wind, 0, 10, 1), timing: timing(each.timing), keys, cels, moves, blink, talk: mouths ? { part: line(each.talk.part, 64) || "mouth", cels: mouths } : null };
      });
      if (!layers.ok) return layers.error;
      const eye = isObject(raw.camera) ? raw.camera : {}, keys = eye.keys === undefined ? [[0, 960, 540, 1, 0]] : keysOf(eye.keys, [960, 540, 1, 0]);
      if (!keys) return `${where} has a camera without \`keys\` of [seconds, x, y, zoom, tilt].`;
      const shake = [];
      for (const each of Array.isArray(eye.shake) ? eye.shake.slice(0, 12) : []) { if (!Array.isArray(each) || each.length !== 3 || each.some((n) => number(n) === null || n < 0)) return `${where} has a shake that is not [from, seconds, amount].`; shake.push([each[0], Math.max(0.01, each[1]), Math.min(200, each[2])]); }
      const say = [];
      for (const each of Array.isArray(raw.say) ? raw.say.slice(0, MAX.says) : []) {
        const at = isObject(each) ? inside(each.at) : null, name = line(each?.id, 64), text = line(each?.text, 200);
        if (at === null || !ID.test(name) || lines.has(name) || !text) return `${where} has a spoken line that needs its own \`id\`, a time inside the shot and its \`text\`.`;
        lines.add(name); say.push({ id: name, at, seconds: within(each.seconds, 0.1, 60, Math.max(1.2, text.length / 8)), by: line(each.by, 64), text, en: line(each.subtitle, 200) });
      }
      const effects = [];
      for (const each of Array.isArray(raw.effects) ? raw.effects.slice(0, 8) : []) { const at = isObject(each) ? inside(each.at ?? 0) : null; if (at === null || !EFFECTS.includes(each.kind)) return `${where} has an effect outside the shot, or one that is not ${EFFECTS.join(", ")}.`; effects.push({ kind: each.kind, at, seconds: Math.min(seconds - at, within(each.seconds, 0.03, 60, seconds)), color: hex(each.color), amount: within(each.amount, 0, 1, 0.5), x: within(each.x, -1, 2, 0.5), y: within(each.y, -1, 2, 0.5), angle: within(each.angle, -360, 360, 0) }); }
      const played = [];
      for (const each of Array.isArray(raw.sounds) ? raw.sounds.slice(0, 24) : []) { const at = isObject(each) ? inside(each.at) : null, sound = line(each?.sound, 64); if (at === null || !heard.has(sound)) return `${where} plays a sound the film does not have, or plays it outside the shot: "${sound}".`; played.push({ at, sound, volume: within(each.volume, 0, 2, 1) }); }
      return { id, title: line(raw.title, 80) || id, note: line(raw.note, 240), seconds, paper: hex(raw.paper) || "#0d0e28", camera: { keys, timing: timing(eye.timing), shake }, layers: layers.list, say, effects, sounds: played };
    });
    if (!shots.ok) return shots;
    if (total > MAX.seconds) return bad(`An anime card lasts at most ${MAX.seconds} seconds; this one is ${Math.round(total)}.`);
    const tunes = new Set(songs.list.map((song) => song.id)), cues = [];
    for (const each of Array.isArray(data.music) ? data.music.slice(0, MAX.cues) : []) {
      const song = line(each?.song, 64), from = number(each?.from), to = number(each?.to);
      if (!tunes.has(song) || from === null || to === null || from < 0 || to <= from) return bad("Each piece of `music` needs a `song` of this film and a time `from` and `to`.");
      cues.push({ song, from, to: Math.min(to, total), volume: within(each.volume, 0, 2, 1) });
    }
    return { ok: true, data: { note: line(data.note, 240), pencil: data.pencil === true, seconds: total, sheets: sheets.list, shots: shots.list, sounds: sounds.list, songs: songs.list, music: cues } };
  }

  const drawingsText = (data) => [...(data.note ? [data.note] : []), ...data.drawings.map((each) => `${each.name}${each.note ? `: ${each.note}` : ""} (${each.parts.length} part${each.parts.length === 1 ? "" : "s"})`)];
  const animeText = (data) => [...(data.note ? [data.note] : []), `${data.shots.length} shot${data.shots.length === 1 ? "" : "s"}, ${Math.round(data.seconds * 10) / 10} seconds.`,
    ...data.shots.flatMap((shot, index) => [`${index + 1}. ${shot.title} (${Math.round(shot.seconds * 10) / 10} s)${shot.note ? `: ${shot.note}` : ""}`, ...shot.say.map((said) => `   ${said.text}${said.en ? ` (${said.en})` : ""}`)])];
  return { drawings, anime, drawingsText, animeText };
}

/** The cards of drawings a film is played from, as they are now in the conversation, or why one is not there. */
export function animeSheets(data, index) {
  return data.sheets.map((sheet) => {
    const newest = index.latest.get(sheet.widget), source = newest ? index.sources.get(`${sheet.widget}@${newest.version}`) : undefined;
    if (source === undefined) return { ...sheet, source: "", reason: index.broken?.has(sheet.widget) ? `The card \`${sheet.widget}\` did not pass its check: ${index.broken.get(sheet.widget)}` : `No card named \`${sheet.widget}\` is in this conversation.` };
    return index.types?.get(sheet.widget) === "drawings" ? { ...sheet, source, reason: "" } : { ...sheet, source: "", reason: `\`${sheet.widget}\` is not a card of drawings.` };
  });
}
