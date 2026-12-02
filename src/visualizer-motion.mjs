/**
 * Paint once, continuously for ordinary animation, or periodically for measured
 * audio when reduced-motion/eco mode has disabled decorative animation.
 */
export function measuredMeterCadence(reduced, live) {
  return {
    continuous: !reduced && live,
    sampled: reduced && live,
  };
}

export function runMeterDrawing({
  draw,
  continuous,
  sampled,
  requestFrame = requestAnimationFrame,
  cancelFrame = cancelAnimationFrame,
  setTimer = (paint) => window.setInterval(paint, 200),
  clearTimer = (timer) => window.clearInterval(timer),
  now = () => performance.now(),
}) {
  let closed = false;
  let frame = 0;
  let timer = null;
  const paint = (time) => {
    if (closed) return;
    draw(time);
    if (continuous) frame = requestFrame(paint);
  };
  frame = requestFrame(paint);
  if (!continuous && sampled) timer = setTimer(() => paint(now()));
  return () => {
    closed = true;
    cancelFrame(frame);
    if (timer !== null) clearTimer(timer);
  };
}
