// Final receipt checks independent of native Accessibility driver and after normal app exit.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { lstat, readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export function verifyNativeEvidence(evidence, png) {
  const pngSha256 = createHash("sha256").update(png).digest("hex");
  assert.deepEqual(evidence, {
    draft_shown: true, png_sha256: pngSha256, png_bytes: png.length,
    width: 41, height: 31, pixels_checked: 1271,
  }, "Native draft and pixel receipt must match saved PNG");
  assert(png.length > 8 && png.length <= 32768 &&
    png.subarray(0, 8).equals(Buffer.from([137,80,78,71,13,10,26,10])), "Expected bounded PNG");
  return { ...evidence, chat_messages: 0 };
}

export async function verifyClipboardTrial(profile, id, receipt) {
  assert.match(id, /^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/i);
  const chat = join(profile, "conversations");
  const entries = await readdir(chat);
  assert.deepEqual(entries.filter(name => name.endsWith(".jsonl")), [id + ".jsonl"]);
  const events = (await readFile(join(chat, id + ".jsonl"), "utf8")).split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
  assert(events.every(event => event.kind === "system" && event.conversation === id), "Unexpected chat message");
  assert.deepEqual(entries.filter(name => name.endsWith(".files")), [id + ".files"]);
  const attachments = join(chat, id + ".files");
  const names = await readdir(attachments);
  assert.equal(names.length, 1);
  assert.match(names[0], /^[a-f0-9]{8}-clipboard-1\.png$/);
  const file = join(attachments, names[0]);
  const metadata = await lstat(file);
  assert(metadata.isFile() && !metadata.isSymbolicLink() && metadata.size <= 32768);
  assert((await lstat(receipt)).isFile() && (await lstat(receipt)).size <= 2048);
  return verifyNativeEvidence(JSON.parse(await readFile(receipt, "utf8")), await readFile(file));
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  assert.equal(process.argv.length, 5, "Expected isolated profile, chat UUID, native receipt");
  console.log(JSON.stringify(await verifyClipboardTrial(...process.argv.slice(2)), null, 2));
}
