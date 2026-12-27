import assert from "node:assert/strict";
import test from "node:test";
import { brightness, FLASH_HEIGHT, FLASH_WIDTH, flashMeter, flashWarning } from "../src/flash-check.mjs";

/** The busiest second of a video whose brightness is given frame by frame, 30 to the second. */
const busiest = (frames) => { const meter = flashMeter(30); for (const value of frames) meter.add(Array.isArray(value) ? value : [value, value, value, value, value]); return meter.worst(); };
const blinks = (count, hold) => Array.from({ length: count * 2 }, (_, index) => Array(hold).fill(index % 2 ? 0.9 : 0)).flat();
const still = (seconds) => Array(seconds * 30).fill(0);

test("a still picture, one cut and a slow fade are not flashing", () => {
  assert.equal(busiest(still(3)).flashes, 0);
  assert.equal(busiest([...still(1), ...Array(30).fill(0.9)]).flashes, 0.5);
  assert.ok(busiest(Array.from({ length: 300 }, (_, index) => (1 - Math.cos(index / 30 * Math.PI)) / 2)).flashes <= 1);
});

test("three flashes in a second pass and more than three are reported, with the time", () => {
  // Blinking three times a second, and six times a second after four quiet seconds.
  const slow = busiest(blinks(9, 5));
  assert.ok(slow.flashes <= 3, String(slow.flashes));
  assert.equal(flashWarning(slow), "");
  const fast = busiest([...still(64), ...blinks(12, 2)]);
  assert.ok(fast.flashes > 3 && fast.at >= 64 && fast.at < 66, JSON.stringify(fast));
  assert.match(flashWarning(fast), /about 1:0[45] this video flashes more than 3 times/);
});

test("small changes and changes among bright pictures do not count, one quarter alone does", () => {
  assert.equal(busiest(Array.from({ length: 90 }, (_, index) => (index % 2 ? 0.55 : 0.5))).flashes, 0);
  assert.equal(busiest(Array.from({ length: 90 }, (_, index) => (index % 2 ? 1 : 0.85))).flashes, 0);
  assert.ok(busiest(Array.from({ length: 90 }, (_, index) => [0.05, index % 4 < 2 ? 0 : 0.2, 0, 0, 0])).flashes > 3);
});

test("brightness is measured for the whole picture and for each quarter", () => {
  const pixels = new Uint8ClampedArray(FLASH_WIDTH * FLASH_HEIGHT * 4);
  for (let y = 0; y < FLASH_HEIGHT / 2; y += 1) for (let x = FLASH_WIDTH / 2; x < FLASH_WIDTH; x += 1) pixels.fill(255, (y * FLASH_WIDTH + x) * 4, (y * FLASH_WIDTH + x) * 4 + 4);
  const values = brightness(pixels).map((value) => Math.round(value * 1000) / 1000);
  assert.deepEqual(values, [0.25, 0, 1, 0, 0]);
});
