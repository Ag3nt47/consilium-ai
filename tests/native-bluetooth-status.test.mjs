import assert from "node:assert/strict";
import test from "node:test";
import { startBluetoothStatusPolling } from "../src/native-bluetooth-status.ts";

const ready = { supported: true, enabled: true, detail: "Ready", endpoint: null };

function mount(t) {
  t.mock.timers.enable({ apis: ["setTimeout", "setInterval"] });
  const reads = [];
  const save = Promise.withResolvers();
  const api = {
    bluetoothStatus() {
      const read = Promise.withResolvers();
      reads.push(read);
      return read.promise;
    },
    bluetoothSetEnabled: () => save.promise,
  };
  const writes = [];
  const record = (value) => writes.push(value);
  const poller = startBluetoothStatusPolling(api, record, record, record);
  t.after(poller.stop);
  return { reads, save, writes, ...poller, tick: (ms) => t.mock.timers.tick(ms) };
}

test("a six-second Bluetooth status read survives the five-second poll", async (t) => {
  const { reads, writes, tick } = mount(t);
  tick(6_000);
  reads[0].resolve(ready);
  await Promise.resolve();
  assert.ok(writes.includes(ready));
  assert.equal(reads.length, 1);
  tick(4_000);
  assert.equal(reads.length, 2);
});

test("a stalled read times out, retries, and cannot overwrite recovery", async (t) => {
  const { reads, writes, tick } = mount(t);
  tick(10_000);
  assert.match(writes.at(-1) ?? "", /timed out/i);
  tick(5_000);
  assert.equal(reads.length, 2);
  reads[1].resolve(ready);
  await Promise.resolve();
  assert.deepEqual(writes.slice(-2), [ready, ""]);
  const count = writes.length;
  reads[0].reject(new Error("late failure"));
  await Promise.resolve();
  assert.equal(writes.length, count);
});

test("an expired response cannot release the retry while it is still pending", async (t) => {
  const { reads, writes, tick } = mount(t);
  tick(10_000);
  if (reads.length === 1) tick(5_000);
  assert.equal(reads.length, 2);
  reads[0].resolve(ready);
  await Promise.resolve();
  tick(5_000);
  assert.equal(reads.length, 2);
  assert.ok(!writes.includes(ready));
  reads[1].resolve(ready);
  await Promise.resolve();
  assert.deepEqual(writes.slice(-2), [ready, ""]);
});

test("a rejected read releases the next poll immediately", async (t) => {
  const { reads, writes, tick } = mount(t);
  reads[0].reject(new Error("adapter unavailable"));
  await Promise.resolve();
  assert.match(writes.at(-1), /adapter unavailable/);
  tick(5_000);
  assert.equal(reads.length, 2);
  reads[1].resolve(ready);
  await Promise.resolve();
  assert.deepEqual(writes.slice(-2), [ready, ""]);
});

test("saving a Bluetooth setting supersedes a pending read and its timeout", async (t) => {
  const { reads, save, writes, change, tick } = mount(t);
  const saving = change(false);
  tick(12_000);
  assert.equal(reads.length, 1);
  assert.deepEqual(writes, [true, ""]);
  const off = { ...ready, enabled: false, detail: "Off" };
  save.resolve(off);
  await saving;
  reads[0].resolve(ready);
  await Promise.resolve();
  assert.deepEqual(writes.slice(-2), [off, false]);
  tick(3_000);
  assert.equal(reads.length, 2);
});

test("unmount stops polling and ignores a late Bluetooth response", async (t) => {
  const { reads, writes, stop, tick } = mount(t);
  stop();
  tick(30_000);
  reads[0].resolve(ready);
  await Promise.resolve();
  assert.equal(reads.length, 1);
  assert.deepEqual(writes, []);
});
