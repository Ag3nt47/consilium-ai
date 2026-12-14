const [port, action] = process.argv.slice(2);
const url = new URL("http://127.0.0.1");
url.port = port;
url.pathname = "/json/list";
const response = await fetch(url, { signal: AbortSignal.timeout(1500) });
if (!response.ok) throw new Error("WebView2 did not return a target list");
const targets = await response.json();
const target = targets.find((item) => item.type === "page" && (
  item.title === "Consilium" || new URL(item.url).hostname === "tauri.localhost"
));
if (!target) {
  throw new Error("No Consilium WebView2 target: " + targets.map((item) => item.type + ":" + item.title).join(", "));
}
const wsUrl = new URL(target.webSocketDebuggerUrl);
if (wsUrl.hostname !== "127.0.0.1" && wsUrl.hostname !== "localhost") {
  throw new Error("Refusing a WebView2 connection outside loopback");
}
const socket = new WebSocket(wsUrl);
const snapshot = (mode) => {
  const cards = Array.from(document.querySelectorAll(".material-card"));
  const card = cards.find((item) => item.querySelector(".material-title")?.textContent.trim() === "Hosted Windows Save Probe");
  const button = Array.from(card?.querySelectorAll("button") || []).find((item) => item.textContent.trim() === "Export");
  if (!button) {
    const sameChat = Array.from(document.querySelectorAll("button")).find((item) =>
      item.textContent.trim() === "Hosted Windows Save Probe");
    if (mode === "probe" && sameChat) sameChat.click();
    return { ready: false, title: document.title, cardCount: cards.length,
      body: document.body?.innerText.slice(0, 600), sameChat: Boolean(sameChat) };
  }
  if (mode === "export") button.click();
  return { ready: !button.disabled, status: card.querySelector(".material-note")?.textContent || "" };
};
const timer = setTimeout(() => { socket.close(); process.exitCode = 2; }, 4000);
socket.addEventListener("open", () => {
  socket.send(JSON.stringify({
    id: 1,
    method: "Runtime.evaluate",
    params: {
      expression: "(" + snapshot.toString() + ")(" + JSON.stringify(action) + ")",
      returnByValue: true,
    },
  }));
}, { once: true });
socket.addEventListener("message", (event) => {
  const message = JSON.parse(event.data);
  if (message.id !== 1) return;
  clearTimeout(timer);
  socket.close();
  if (message.error || message.result.exceptionDetails) {
    throw new Error("WebView2 material fixture could not be evaluated");
  }
  console.log(JSON.stringify(message.result.result.value));
});
socket.addEventListener("error", () => {
  clearTimeout(timer);
  process.exitCode = 2;
}, { once: true });
