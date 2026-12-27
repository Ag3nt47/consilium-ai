// Counts how often a video flashes, while it is made. The web guideline on seizures (WCAG 2.3.1)
// allows at most three flashes in any second, a flash being a pair of opposing changes in
// brightness of a tenth of the full range whose darker end is under 0.8. This measures the whole
// picture and each quarter of it. It does not measure red flashes, and it is not a certified test.

export const FLASH_LIMIT = 3;
export const FLASH_WIDTH = 64;
export const FLASH_HEIGHT = 36;

const LINEAR = Float64Array.from({ length: 256 }, (_, value) => {
  const part = value / 255;
  return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
});

/** The brightness of a 64 by 36 picture (RGBA): the whole of it, then its four quarters. */
export function brightness(pixels) {
  const quarters = [0, 0, 0, 0];
  for (let y = 0, at = 0; y < FLASH_HEIGHT; y += 1) {
    for (let x = 0; x < FLASH_WIDTH; x += 1, at += 4) {
      quarters[(y < FLASH_HEIGHT / 2 ? 0 : 2) + (x < FLASH_WIDTH / 2 ? 0 : 1)] += 0.2126 * LINEAR[pixels[at]] + 0.7152 * LINEAR[pixels[at + 1]] + 0.0722 * LINEAR[pixels[at + 2]];
    }
  }
  const each = quarters.map((sum) => sum / (FLASH_WIDTH * FLASH_HEIGHT / 4));
  return [each.reduce((sum, value) => sum + value, 0) / 4, ...each];
}

/** Follows one part of the picture, and says at which frames its brightness turned round. */
function swings() {
  let low = Infinity, high = -Infinity, going = 0;
  return (value) => {
    if (going <= 0) low = Math.min(low, value);
    if (going >= 0) high = Math.max(high, value);
    if (going <= 0 && value - low >= 0.1 && low < 0.8) { going = 1; high = value; return true; }
    if (going >= 0 && high - value >= 0.1 && value < 0.8) { going = -1; low = value; return true; }
    return false;
  };
}

/** Give it every frame's `brightness`; `worst` is the busiest second: its flashes, and when it began. */
export function flashMeter(fps) {
  const parts = Array.from({ length: 5 }, () => ({ turned: swings(), recent: [] }));
  let frame = 0;
  const worst = { flashes: 0, at: 0 };
  return {
    add(values) {
      for (const [index, part] of parts.entries()) {
        if (!part.turned(values[index])) continue;
        part.recent.push(frame);
        while (part.recent[0] <= frame - fps) part.recent.shift();
        const flashes = part.recent.length / 2;
        if (flashes > worst.flashes) { worst.flashes = flashes; worst.at = part.recent[0] / fps; }
      }
      frame += 1;
    },
    worst: () => ({ ...worst }),
  };
}

const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/** What to tell the person about a video that flashes too fast, or nothing. */
export const flashWarning = ({ flashes, at }) => (flashes > FLASH_LIMIT
  ? `Careful: at about ${clock(at)} this video flashes more than ${FLASH_LIMIT} times in one second, which can cause seizures in some people. Slow that part down before you share it.`
  : "");
