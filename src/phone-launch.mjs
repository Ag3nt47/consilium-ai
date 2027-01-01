// Only the native process knows how to launch anything. Describe its fixed choices locally.
const actions = {
  terminal: "Open a terminal on this computer?",
  vscode: "Open Visual Studio Code on this computer?",
  dashboard: "Bring the Consilium window to the front?",
};

export function launchQuestion(request, now) {
  if (!request || typeof request.id !== "string" || !request.id.trim()
    || typeof request.target !== "string" || !Object.prototype.hasOwnProperty.call(actions, request.target)
    || !Number.isSafeInteger(request.expires_ms) || request.expires_ms <= now) return null;
  return actions[request.target];
}

// Read the request again after the click. A stale click cannot apply to a replacement,
// even if it asks for the same app. The native command checks ownership and expiry too.
export async function answerLaunch(item, approve, read, current, decide, now = Date.now) {
  if (typeof approve !== "boolean" || !launchQuestion(item, now()) || !current()) return null;
  const fresh = await read();
  if (!current() || !launchQuestion(fresh, now()) || fresh.id !== item.id
    || fresh.target !== item.target || fresh.expires_ms !== item.expires_ms) return null;
  return decide({ id: item.id, approve });
}
