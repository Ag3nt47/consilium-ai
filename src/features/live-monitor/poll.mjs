const SOURCES = ["link", "tools"];
const DEFAULT_INTERVAL = 5_000;

function errorText(error) {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Poll independent monitor sources. A slow or failed connector read must not
 * stop the peer status read (or prevent a later retry of either source).
 */
export function createMonitorPollers(readers, publish, clock = globalThis, interval = DEFAULT_INTERVAL, visible = () => true) {
  let stopped = false;
  const timers = new Map();
  const busy = new Set();

  const schedule = (source) => {
    if (stopped || timers.has(source)) return;
    timers.set(source, clock.setTimeout(() => {
      timers.delete(source);
      void run(source);
    }, interval));
  };
  const run = async (source) => {
    if (stopped || busy.has(source)) return;
    if (!visible()) {
      schedule(source);
      return;
    }
    busy.add(source);
    try {
      const value = await readers[source]();
      if (!stopped) publish({ source, ok: true, value });
    } catch (error) {
      if (!stopped) publish({ source, ok: false, error: errorText(error) });
    } finally {
      busy.delete(source);
      schedule(source);
    }
  };
  for (const source of SOURCES) void run(source);
  return () => {
    stopped = true;
    for (const timer of timers.values()) clock.clearTimeout(timer);
    timers.clear();
  };
}
