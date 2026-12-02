// Picks each AI's read-aloud voice from the installed system voices. Kept apart from voice.ts so
// Node tests can run it without a browser.

/** Preferred voices per AI, best first. macOS and Windows names are mixed; each AI keeps a
 *  distinct sound (Claude British, ChatGPT and Gemini American with different timbres). */
export const PREFERRED = {
  claude: ["Daniel", "Ryan", "Thomas", "Arthur", "Oliver", "Jamie", "Rishi", "Fred"],
  gpt: ["Ava", "Samantha", "Aria", "Jenny", "Zoe", "Allison", "Susan", "Victoria"],
  gemini: ["Evan", "Andrew", "Brian", "Nathan", "Reed", "Guy", "Aaron", "Tom", "Alex"],
};

/** 2 for Windows "Natural" and macOS "Premium" voices, 1 for macOS "Enhanced" or "Neural", else 0. */
export function voiceQuality(name) {
  if (/\b(Natural|Premium)\b/i.test(name)) return 2;
  if (/\b(Enhanced|Neural)\b/i.test(name)) return 1;
  return 0;
}

/** The person's name in a voice name: "Microsoft Ryan Online (Natural) - English (United
 *  Kingdom)" → "Ryan", "Ava (Premium)" → "Ava". */
export function voiceBaseName(name) {
  return name.replace(/^Microsoft\s+/i, "").split(/[\s(]/)[0];
}

/**
 * The voice for `agent` among `voices` ({ name, localService }), or null when there are none.
 * The person's own choice (by exact name, or by base name for older saved choices) wins. Then the
 * best quality tier installed: a preferred voice in that tier, then any voice in it, so a Premium
 * or Natural voice beats a basic preferred one. Ties within a tier keep the preference order.
 */
export function pickVoice(agent, voices, chosen = "", localOnly = false) {
  // Offline, or after an online voice failed: only voices that run on this computer.
  if (localOnly && voices.some((v) => v.localService)) voices = voices.filter((v) => v.localService);
  if (!voices.length) return null;
  if (chosen) {
    const exact = voices.find((v) => v.name === chosen);
    if (exact) return exact;
    const same = voices.filter((v) => voiceBaseName(v.name) === voiceBaseName(chosen));
    if (same.length) return best(same);
  }
  const prefs = PREFERRED[agent] ?? [];
  const others = new Set(Object.entries(PREFERRED).filter(([a]) => a !== agent).flatMap(([, n]) => n));
  const top = Math.max(...voices.map((v) => voiceQuality(v.name)));
  for (let tier = top; tier >= 0; tier--) {
    const inTier = voices.filter((v) => voiceQuality(v.name) === tier);
    for (const n of prefs) {
      const v = best(inTier.filter((x) => voiceBaseName(x.name) === n));
      if (v) return v;
    }
    // A good voice no AI prefers, picked by a stable hash; skips voices preferred by another AI
    // so two AIs don't end up sounding the same.
    if (tier > 0) {
      const free = inTier.filter((v) => !others.has(voiceBaseName(v.name)));
      if (free.length) return free[hash(agent) % free.length];
    }
  }
  const local = voices.filter((v) => v.localService);
  const pool = local.length ? local : voices;
  return pool[hash(agent) % pool.length];
}

function best(list) {
  let pick = null;
  for (const v of list) if (!pick || voiceQuality(v.name) > voiceQuality(pick.name)) pick = v;
  return pick;
}

function hash(s) {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return h;
}
