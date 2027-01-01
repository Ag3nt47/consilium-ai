// Read both scopes separately. One off switch does not cancel the other.
export function policies(conversation, chat, council) {
  const rows = [];
  if (conversation) rows.push({
    id: "chat", title: "Auto-run in this chat", on: chat?.on ?? null,
    note: chat?.full_capacity
      ? "Turning this off also removes this chat’s Full capacity grant. Other chats keep their settings."
      : "Applies to this chat on this computer. A linked computer keeps its own settings.",
  });
  rows.push({
    id: "commands", title: "Full-capacity commands", on: council?.auto_run_commands ?? null,
    note: "All chats owned by this computer. Individual Auto-run grants can still run commands.",
  }, {
    id: "continue", title: "Auto-continue", on: council?.auto_continue ?? null,
    note: "Automatic task board rounds across this computer. Night shift jobs have their own controls.",
  });
  return rows;
}

// This surface can only revoke. Never confirm a change until the app reports success.
export async function turnOff(api, scope, conversation, current) {
  if (!conversation || current() !== conversation) throw new Error("Open the original chat to review its controls.");
  if (scope === "chat") {
    const result = await api.setChatAutoRun(conversation, false);
    if (result.on !== false || result.full_capacity !== false) throw new Error("The chat grant is still active.");
    return;
  }
  if (scope === "commands") return api.setAutoRunCommands(false);
  if (scope === "continue") return api.setAutoContinue(false);
  throw new Error("Unknown automation setting.");
}

// A provider refresh can return after a confirmed setting change.
export function preserveSettings(fetched, current, started, latest) {
  if (!current || started === latest) return fetched;
  return { ...fetched, auto_run_commands: current.auto_run_commands, auto_continue: current.auto_continue };
}

// Keep reporting in-flight command boxes after the final automatic grant is removed.
export function keepWatching(enabled, localCount, snapshot, conversation) {
  return enabled || localCount > 0 || (snapshot?.conversation === conversation && (snapshot?.keys.size ?? 0) > 0);
}
