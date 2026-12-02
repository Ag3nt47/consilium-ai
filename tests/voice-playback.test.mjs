import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import vm from "node:vm";
import * as picker from "../src/voice-pick.mjs";

const source = await readFile(new URL("../src/voice.ts", import.meta.url), "utf8");
const require = createRequire(import.meta.url);
let compiled = null;
try {
  const packagePath = require.resolve("typescript/package.json");
  const compilerPackage = JSON.parse(await readFile(packagePath, "utf8"));
  const compiler = resolve(dirname(packagePath), compilerPackage.bin.tsc);
  const temporaryRoot = resolve(tmpdir());
  const prefix = "consilium-voice-playback-";
  const scratch = await mkdtemp(join(temporaryRoot, prefix));
  try {
    const entry = join(scratch, "voice.ts");
    const output = join(scratch, "out");
    await writeFile(entry, source, "utf8");
    // Compile the unchanged module; runtime imports are supplied by the sandbox.
    execFileSync(process.execPath, [
      compiler,
      "--target", "ES2022",
      "--module", "CommonJS",
      "--noCheck",
      "--outDir", output,
      entry,
    ], {
      cwd: scratch,
      encoding: "utf8",
      windowsHide: true,
      timeout: 60_000,
    });
    compiled = await readFile(join(output, "voice.js"), "utf8");
  } finally {
    if (dirname(scratch) !== temporaryRoot || !basename(scratch).startsWith(prefix)) {
      throw new Error("Unexpected temporary directory; refusing cleanup");
    }
    await rm(scratch, { recursive: true, force: true });
  }
} catch (error) {
  if (error?.code !== "MODULE_NOT_FOUND") throw error;
}

const playbackTest = compiled === null ? test.skip : test;

function playback({ voices, online = true }) {
  const spoken = [];
  const reports = [];
  const timers = new Map();
  let timerId = 0;
  const schedule = (callback) => {
    timers.set(++timerId, callback);
    return timerId;
  };
  const clear = (id) => timers.delete(id);
  const synth = {
    speaking: false,
    pending: false,
    paused: false,
    getVoices: () => voices,
    speak: (utterance) => spoken.push(utterance),
    cancel() {},
    pause() {},
    resume() {},
    addEventListener() {},
    removeEventListener() {},
  };
  class Utterance {
    constructor(text) {
      this.text = text;
      this.voice = null;
    }
  }
  const navigator = { onLine: online };
  const localStorage = {
    getItem: () => null,
    setItem() {},
    removeItem() {},
  };
  const window = {
    speechSynthesis: synth,
    SpeechSynthesisUtterance: Utterance,
    navigator,
    localStorage,
    setInterval: schedule,
    clearInterval: clear,
    setTimeout: schedule,
    clearTimeout: clear,
    addEventListener() {},
    removeEventListener() {},
  };
  const module = { exports: {} };
  vm.runInNewContext(compiled, {
    module,
    exports: module.exports,
    require(id) {
      if (id === "./voice-pick.mjs") return picker;
      const unexpectedRecording = () => {
        throw new Error("Playback must not start recording or transcription");
      };
      if (id === "./pcm-capture.worklet.js?worker&url") {
        return { default: "capture.js" };
      }
      if (id === "./microphone.mjs") {
        return { microphone: { acquire: unexpectedRecording } };
      }
      if (id === "./pcm-listener.mjs") {
        return { createPcmListener: unexpectedRecording };
      }
      if (id === "./transcription") {
        return {
          cancelTranscription: unexpectedRecording,
          getTranscriptionStatus: unexpectedRecording,
          transcribePcm: unexpectedRecording,
        };
      }
      throw new Error(`Unexpected runtime import: ${id}`);
    },
    window,
    navigator,
    localStorage,
    speechSynthesis: synth,
    SpeechSynthesisUtterance: Utterance,
    setInterval: schedule,
    clearInterval: clear,
    setTimeout: schedule,
    clearTimeout: clear,
    console,
  }, { filename: "voice.ts" });
  const api = module.exports;
  const speaker = new api.Speaker((state) => reports.push(state));
  return { api, speaker, spoken, reports };
}

const remote = {
  name: "Microsoft Ryan Online (Natural) - English (United Kingdom)",
  lang: "en-GB",
  localService: false,
};
const local = { name: "Daniel", lang: "en-GB", localService: true };

playbackTest("failed online playback retries locally and ignores stale callbacks", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "First reply.");
  speaker.say("claude", "Claude", "Second reply.");
  assert.equal(spoken.length, 1);
  assert.equal(spoken[0].voice, remote);

  const failed = spoken[0];
  failed.onerror({ error: "network" });
  assert.equal(spoken.length, 2);
  assert.equal(spoken[1].voice, local);

  failed.onend();
  failed.onerror({ error: "network" });
  assert.equal(spoken.length, 2, "stale events must not advance the queue");

  spoken[1].onend();
  assert.equal(spoken.length, 3);
  assert.equal(spoken[2].voice, local, "cooldown must also cover queued replies");
  spoken[2].onend();
  assert.equal(reports.at(-1).current, null);
  assert.equal(reports.at(-1).queued.length, 0);
  speaker.stop();
});

playbackTest("failure of the local retry finishes without another attempt", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "A reply.");
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 2);
  spoken[1].onerror({ error: "synthesis-failed" });
  assert.equal(spoken.length, 2);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("an unavailable local fallback never repeats the failed online voice", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote] });
  speaker.say("claude", "Claude", "A reply.");
  assert.equal(spoken.length, 1);
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 1);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("offline playback, previews and acknowledgements avoid unspecified voices", () => {
  const { api, speaker, spoken } = playback({ voices: [remote], online: false });
  api.previewVoice("claude", "Claude");
  speaker.sayThinking("claude", "Claude");
  speaker.say("claude", "Claude", "A reply.");
  assert.equal(spoken.length, 0);
  speaker.stop();
});

playbackTest("failure after playback starts does not repeat the reply", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "A reply.");
  spoken[0].onstart();
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 1);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("a queued answer starts once after its Thinking acknowledgement", () => {
  const { speaker, spoken, reports } = playback({ voices: [local] });
  speaker.sayThinking("claude", "Claude");
  assert.equal(spoken.length, 1);
  assert.equal(spoken[0].rate, 1.15);

  const acknowledgement = spoken[0];
  speaker.say("claude", "Claude", "The actual answer.");
  assert.equal(spoken.length, 1, "the answer waits for the acknowledgement");
  assert.equal(reports.at(-1).queued.length, 1);

  acknowledgement.onend();
  assert.equal(spoken.length, 2, "the answer starts when the acknowledgement finishes");
  assert.equal(spoken[1].text, "Claude: The actual answer.");

  acknowledgement.onend();
  assert.equal(spoken.length, 2, "a stale acknowledgement callback cannot start it twice");
  spoken[1].onend();
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

if (compiled === null) {
  test("voice playback tests run after frontend dependencies are installed", {
    skip: "TypeScript is unavailable before npm ci",
  }, () => {});
}
