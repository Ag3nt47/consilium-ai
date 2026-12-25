(() => {
  "use strict";
  // Gives this document its own line to Consilium. A port belongs to the document that made it and
  // dies with it, so a page that opens in the same frame afterwards cannot use this page's Allow.
  // This runs before any script of the page itself. See src/window-bridge.mjs.
  const host = window.parent;
  if (host === window) return;
  const { port1, port2 } = new MessageChannel();
  host.postMessage({ consiliumPort: 1 }, "*", [port2]);
  port1.onmessage = (event) => window.dispatchEvent(new MessageEvent("message", { data: event.data }));
  Object.defineProperty(window, "parent", {
    configurable: true,
    writable: true,
    value: Object.freeze({ postMessage: (message) => port1.postMessage(message) }),
  });
})();
