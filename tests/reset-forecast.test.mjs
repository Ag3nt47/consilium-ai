import { test } from "node:test";
import assert from "node:assert/strict";
import { resetAnnouncement, resetsAvailableLabel } from "../src/reset-forecast.mjs";

const signal = {
  alert_event_id: "signal:2127647342405054646:likely",
  score: { band: "dated_commitment", value: 93 },
  summary: "Global reset tomorrow around 4pm PST. We're so back",
  window: { target_at: "2026-12-02T00:00:00.000Z", time_zone: "America/Los_Angeles" },
};

test("only the summary is shown for structured and cached JSON announcements", () => {
  for (const value of [signal, JSON.stringify(signal), JSON.stringify(JSON.stringify(signal)), signal.summary]) {
    assert.equal(resetAnnouncement(value), signal.summary);
  }
});

test("invalid or unfamiliar API data leaves the probability fallback available", () => {
  for (const value of [null, undefined, true, 93, [], {}, { summary: [] }, { summary: {} },
    { summary: "" }, "  ", "null", "true", "93", "[]", "{}", '{"summary":', '["broken', '"broken']) {
    assert.equal(resetAnnouncement(value), null, JSON.stringify(value));
  }
});

test("legacy text is normalized and long Unicode announcements are bounded", () => {
  assert.equal(resetAnnouncement("  Reset\n\t around   4 PM  "), "Reset around 4 PM");
  const result = resetAnnouncement("🌊".repeat(400));
  assert.equal(Array.from(result).length, 280);
  assert.equal(result, "🌊".repeat(279) + "…");
});

test("deeply encoded data cannot bypass the decode bound", () => {
  assert.equal(resetAnnouncement(JSON.stringify(JSON.stringify(JSON.stringify(signal)))), null);
});

test("unused resets replace the reset chance, and none brings the chance back", () => {
  assert.equal(resetsAvailableLabel({ resets_available: 1 }), "1 Reset Available");
  assert.equal(resetsAvailableLabel({ resets_available: 3 }), "3 Resets Available");
  for (const usage of [null, undefined, {}, { resets_available: 0 }, { resets_available: null }, { resets_available: -1 }, { resets_available: 1.5 }]) {
    assert.equal(resetsAvailableLabel(usage), null, JSON.stringify(usage));
  }
});
