// When a 3D view draws. A view that nobody can see asks for no frames at all, and one that is
// standing still keeps its last picture instead of making the same one sixty times a second.

/**
 * `move()` advances the view and says whether anything moved; `render()` draws it.
 * `everyMs` is the least time between two steps (Eco).
 */
export function createDrawingLoop({ move, render, everyMs = 0, request = requestAnimationFrame, cancel = cancelAnimationFrame }) {
  let frame = 0;
  let last = -Infinity;
  let due = true;
  const step = (now) => {
    frame = request(step);
    if (now - last < everyMs) return;
    last = now;
    if (move() || due) {
      due = false;
      render();
    }
  };
  const stop = () => {
    if (frame) cancel(frame);
    frame = 0;
  };
  return {
    /** Whether the view can be seen. Coming back into view draws it again. */
    show(visible) {
      if (!visible) stop();
      else if (!frame) {
        due = true;
        frame = request(step);
      }
    },
    /** Something other than a movement changed, such as the size. */
    redraw() { due = true; },
    stop,
  };
}
