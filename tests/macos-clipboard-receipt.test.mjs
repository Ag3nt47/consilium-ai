import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, mkdir, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { verifyNativeEvidence, verifyClipboardTrial } from "../scripts/macos-clipboard-receipt.mjs";

const syntheticBytes = Buffer.from([137,80,78,71,13,10,26,10,0,1,2,3]);
const fixture = {
  draft_shown: true, png_sha256: createHash("sha256").update(syntheticBytes).digest("hex"),
  png_bytes: syntheticBytes.length, width: 41, height: 31, pixels_checked: 1271,
};
test("receipt requires the exact shown draft, complete pixel count and saved bytes", () => {
  assert.equal(verifyNativeEvidence(fixture, syntheticBytes).chat_messages, 0);
  for (const key of Object.keys(fixture)) {
    const wrong = { ...fixture, [key]: null };
    assert.throws(() => verifyNativeEvidence(wrong, syntheticBytes));
  }
  assert.throws(() => verifyNativeEvidence(fixture, Buffer.from([...syntheticBytes, 4])));
  assert.throws(() => verifyNativeEvidence({ ...fixture, extra: false }, syntheticBytes));
});
test("an extra chat log, attachment or message invalidates the installed trial", async () => {
  const root = await mkdtemp(join(tmpdir(), "clipboard-receipt-"));
  try {
    const id = "ea8d4d6d-6234-413c-a934-93f5336b832a";
    const chat = join(root, "conversations");
    const attachments = join(chat, id + ".files");
    const log = join(chat, id + ".jsonl");
    const receipt = join(root, "receipt.json");
    const png = join(attachments, "abc123ef-clipboard-1.png");
    await mkdir(attachments, { recursive: true });
    await writeFile(log, "");
    await writeFile(png, syntheticBytes);
    await writeFile(receipt, JSON.stringify(fixture));
    assert.equal((await verifyClipboardTrial(root, id, receipt)).pixels_checked, 1271);
    await writeFile(log, JSON.stringify({ kind: "user", conversation: id }) + "\n");
    await assert.rejects(verifyClipboardTrial(root, id, receipt), /Unexpected chat message/);
    await writeFile(log, "");
    await writeFile(join(chat, "wrong.jsonl"), "");
    await assert.rejects(verifyClipboardTrial(root, id, receipt));
    await rm(join(chat, "wrong.jsonl"));
    await writeFile(join(attachments, "extra.png"), syntheticBytes);
    await assert.rejects(verifyClipboardTrial(root, id, receipt));
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
