// One listener for `consilium://signal`, shared by every feature: each asks for its own topic.
// A topic is a name such as "missions/progress". Asking for "missions/*" hears every one below it.

export const SIGNAL_EVENT = "consilium://signal";

export function createSignalBus() {
  const wanted = new Map();
  return {
    /** Hears one topic. Returns the way to stop. */
    on(topic, hear) {
      const mine = { hear };
      if (!wanted.has(topic)) wanted.set(topic, new Set());
      wanted.get(topic).add(mine);
      return () => {
        const set = wanted.get(topic);
        set?.delete(mine);
        if (set && !set.size) wanted.delete(topic);
      };
    },
    /** Hands a signal to whoever asked for it. One that throws does not keep it from the others. */
    deliver(message) {
      const topic = message?.topic;
      if (typeof topic !== "string" || !topic) return 0;
      let heard = 0;
      for (const [asked, set] of [...wanted]) {
        if (asked !== topic && !(asked.endsWith("/*") && topic.startsWith(asked.slice(0, -1)))) continue;
        for (const { hear } of [...set]) {
          heard += 1;
          try { hear(message.payload, topic); } catch (error) { console.error(`A feature could not read the signal ${topic}.`, error); }
        }
      }
      return heard;
    },
  };
}
