import test from "node:test";
import assert from "node:assert/strict";
import { runMeterDrawing } from "../src/visualizer-motion.mjs";

function scheduler({ continuous = false, sampled = false, level = 0 } = {}) {
  let frame;
  let timer;
  const cancelled = [];
  const cleared = [];
  const heights = [];
  const stop = runMeterDrawing({
    draw: () => heights.push(Math.max(2, level * 18)),
    continuous,
    sampled,
    requestFrame: (callback) => {
      frame = callback;
      return 7;
    },
    cancelFrame: (id) => cancelled.push(id),
    setTimer: (callback) => {
      timer = callback;
      return 11;
    },
    clearTimer: (id) => cleared.push(id),
    now: () => 200,
  });
  return {
    heights,
    paint: () => frame(0),
    sample: () => timer?.(),
    setLevel: (next) => { level = next; },
    stop,
    cancelled,
    cleared,
  };
}

test("reduced-motion playback redraws changed measured samples at low rate", () => {
  const meter = scheduler({ sampled: true });
  meter.paint();
  meter.setLevel(0.8);
  meter.sample();
  assert.deepEqual(meter.heights, [2, 14.4]);
  meter.stop();
  assert.deepEqual(meter.cancelled, [7]);
  assert.deepEqual(meter.cleared, [11]);
});

test("reduced-motion decorative meters paint once without a timer", () => {
  const meter = scheduler();
  meter.paint();
  meter.setLevel(0.8);
  meter.sample();
  assert.deepEqual(meter.heights, [2]);
  meter.stop();
  assert.deepEqual(meter.cleared, []);
});

test("ordinary animation schedules another frame and cancels cleanly", () => {
  const meter = scheduler({ continuous: true });
  meter.paint();
  assert.deepEqual(meter.heights, [2]);
  meter.stop();
  assert.deepEqual(meter.cancelled, [7]);
});
