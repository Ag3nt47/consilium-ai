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
const azureSource = await readFile(new URL("../src/azure-speech.ts", import.meta.url), "utf8");
const require = createRequire(import.meta.url);
let compiled = null;
let compiledAzure = null;
try {
  const packagePath = require.resolve("typescript/package.json");
  const compilerPackage = JSON.parse(await readFile(packagePath, "utf8"));
  const compiler = resolve(dirname(packagePath), compilerPackage.bin.tsc);
  const temporaryRoot = resolve(tmpdir());
  const prefix = "consilium-voice-playback-";
  const scratch = await mkdtemp(join(temporaryRoot, prefix));
  try {
    const entry = join(scratch, "voice.ts");
    const azureEntry = join(scratch, "azure-speech.ts");
    const output = join(scratch, "out");
    await writeFile(entry, source, "utf8");
    await writeFile(azureEntry, azureSource, "utf8");
    // Compile the unchanged module; runtime imports are supplied by the sandbox.
    execFileSync(process.execPath, [
      compiler,
      "--target", "ES2022",
      "--module", "CommonJS",
      "--noCheck",
      "--outDir", output,
      entry,
      azureEntry,
    ], {
      cwd: scratch,
      encoding: "utf8",
      windowsHide: true,
      timeout: 60_000,
    });
    compiled = await readFile(join(output, "voice.js"), "utf8");
    compiledAzure = await readFile(join(output, "azure-speech.js"), "utf8");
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

function playback({ voices, online = true, azure = false, choices = null, synthesize = () => new ArrayBuffer(8) }) {
  const spoken = [];
  const requests = [];
  const audio = [];
  const revoked = [];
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
    getItem: () => choices && JSON.stringify(choices),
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
  const azureModule = { exports: {} };
  vm.runInNewContext(compiledAzure, {
    module: azureModule,
    exports: azureModule.exports,
    require(id) {
      if (id === "@tauri-apps/api/core") return { invoke: async (command, payload) => {
        if (command === "azure_speech_region") return azure ? "eastus" : null;
        assert.equal(command, "synthesize_azure_speech");
        requests.push(payload);
        return synthesize(payload);
      } };
      if (id === "./api") return { IN_APP: azure };
      if (id === "./platform") return { OS: "windows" };
      throw new Error(`Unexpected Azure import: ${id}`);
    },
    Blob,
    URL: {
      createObjectURL: () => `blob:voice-${audio.length}`,
      revokeObjectURL: (url) => revoked.push(url),
    },
    Audio: class {
      constructor(url) {
        this.url = url;
        this.paused = true;
        audio.push(this);
      }
      async play() {
        this.paused = false;
        this.onplaying?.();
      }
      pause() { this.paused = true; }
      removeAttribute() {}
      load() {}
    },
  }, { filename: "azure-speech.ts" });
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
      if (id === "./azure-speech") return azureModule.exports;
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
  return { api, speaker, spoken, reports, requests, audio, revoked, azureReady: azureModule.exports.azureSpeechRegion() };
}

const remote = {
  name: "Microsoft Ryan Online (Natural) - English (United Kingdom)",
  lang: "en-GB",
  localService: false,
};
const local = { name: "Daniel", lang: "en-GB", localService: true };

const settleMedia = () => new Promise((resolve) => setImmediate(resolve));

playbackTest("configured Azure uses per-agent voices and shares the reply and preview queue", async () => {
  const { speaker, spoken, reports, requests, audio, revoked, azureReady } = playback({ voices: [local], azure: true });
  assert.equal(await azureReady, "eastus");
  speaker.say("claude-msi", "Claude", "It's ready.");
  speaker.preview("gemini", "Gemini");
  await settleMedia();
  assert.equal(requests[0].voice, "ryan");
  assert.equal(speaker.speakingText, "Claude: It's ready.");
  assert.equal(audio.length, 1);
  speaker.pause();
  assert.equal(audio[0].paused, true);
  speaker.resume();
  assert.equal(audio[0].paused, false);
  audio[0].onended();
  await settleMedia();
  assert.equal(requests[1].voice, "andrew");
  assert.equal(requests[1].text, "Hello, this is Gemini.");
  audio[1].onended();
  assert.deepEqual(revoked, ["blob:voice-0", "blob:voice-1"]);
  assert.equal(reports.at(-1).current, null);
  assert.equal(spoken.length, 0);
});

playbackTest("offline and explicit installed choices never send a reply to Azure", async () => {
  for (const options of [{ online: false }, { choices: { claude: local.name } }]) {
    const { speaker, spoken, requests, azureReady } = playback({ voices: [local], azure: true, ...options });
    await azureReady;
    speaker.say("claude", "Claude", "Use the system voice.");
    assert.equal(spoken[0].voice, local);
    assert.equal(requests.length, 0);
  }
});

playbackTest("Azure has distinct built-in voices and stable custom presets", async () => {
  const { speaker, requests, audio, azureReady } = playback({ voices: [local], azure: true });
  await azureReady;
  for (const agent of ["gpt", "claude", "gemini", "grok", "deepseek", "planner", "proofreader", "planner"]) {
    speaker.say(agent, agent, "A reply.");
    await settleMedia();
    audio.at(-1).onended();
  }
  const presets = requests.map(({ voice }) => voice);
  assert.deepEqual(presets.slice(0, 5), ["ava", "ryan", "andrew", "brian", "jenny"]);
  assert.equal(new Set(presets.slice(0, 7)).size, 7);
  assert.equal(presets[5], presets[7]);
});

playbackTest("an Azure failure before playback retries the same reply on-device", async () => {
  let fail;
  const { speaker, spoken, requests, azureReady } = playback({
    voices: [remote, local], azure: true,
    synthesize: () => new Promise((_resolve, reject) => { fail = reject; }),
  });
  await azureReady;
  speaker.say("claude", "Claude", "First reply.");
  speaker.say("claude", "Claude", "Second reply.");
  speaker.pause();
  fail(new Error("network offline"));
  await settleMedia();
  assert.equal(spoken.length, 0);
  speaker.resume();
  assert.equal(spoken[0].text, "Claude: First reply.");
  assert.equal(spoken[0].voice, local);
  spoken[0].onend();
  assert.equal(spoken[1].text, "Claude: Second reply.");
  assert.equal(spoken[1].voice, local);
  assert.equal(requests.length, 1);
});

playbackTest("skipping an Azure request discards its late result", async () => {
  let deliver;
  const { speaker, reports, audio, azureReady } = playback({
    voices: [local], azure: true,
    synthesize: () => new Promise((resolve) => { deliver = resolve; }),
  });
  await azureReady;
  speaker.say("claude", "Claude", "Skip me.");
  speaker.skip();
  deliver(new ArrayBuffer(8));
  await settleMedia();
  assert.equal(audio.length, 0);
  assert.equal(reports.at(-1).current, null);
});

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
  const { speaker, spoken } = playback({ voices: [remote], online: false });
  speaker.preview("claude", "Claude");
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
