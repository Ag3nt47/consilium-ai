import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

// Exercise the panel's actual asynchronous handler without a real display or a native capture.
const panel = readFileSync(new URL("../src/features/screen-shot/ScreenShotPanel.tsx", import.meta.url), "utf8");
const lifetime = /^  const alive = useRef\(true\);[\s\S]*?^  use(?:Layout)?Effect\([^\n]*\);/m.exec(panel)?.[0];
const handler = /^  const attach = async \(\) => \{[\s\S]*?^  \};/m.exec(panel)?.[0];
assert.ok(lifetime, "Expected the editor's mount and cleanup");
assert.ok(handler, "Expected the screenshot attachment handler");

function editor() {
  let leave;
  const mount = (setup) => { leave = setup(); };
  const calls = [];
  let encode, save, fail;
  const png = new Promise((resolve) => { encode = resolve; });
  const saved = new Promise((resolve, reject) => { save = resolve; fail = reject; });
  const attach = runInNewContext(lifetime + "\n" + handler + "\nattach", {
    useRef: (current) => ({ current }), useEffect: mount, useLayoutEffect: mount,
    image: {}, edits: [], finished: () => png,
    ctx: { conversation: "chat-a", attachFiles: ([file]) => { calls.push(file); return saved; } },
    onClose: () => calls.push("close"),
    setBusy: () => {}, setProblem: (message) => calls.push(message), sentence: String,
  });
  return { calls, attach, encode, save, fail, leave };
}

test("leaving the editor before PNG encoding finishes discards the export", async () => {
  const e = editor();
  const done = e.attach();
  e.leave();
  e.encode("old.png");
  e.save();
  await done;
  assert.deepEqual(e.calls, []);
});

test("a completed save cannot close a replacement screenshot editor", async () => {
  const e = editor();
  const done = e.attach();
  e.encode("accepted.png");
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(e.calls, ["accepted.png"]);
  e.leave();
  e.save();
  await done;
  assert.deepEqual(e.calls, ["accepted.png"]);
});

test("an active editor attaches one PNG and then closes", async () => {
  const e = editor();
  const done = e.attach();
  e.encode("ready.png");
  e.save();
  await done;
  assert.deepEqual(e.calls, ["ready.png", "close"]);
});

test("a failed save reports an error only in the editor that requested it", async () => {
  for (const closed of [false, true]) {
    const e = editor();
    const done = e.attach();
    e.encode("ready.png");
    await new Promise((resolve) => setImmediate(resolve));
    if (closed) e.leave();
    e.fail("save failed");
    await done;
    assert.deepEqual(e.calls, closed ? ["ready.png"] : ["ready.png", "save failed"]);
  }
});
