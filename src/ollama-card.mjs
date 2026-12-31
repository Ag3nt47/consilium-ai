// What the "Ollama stopped" card says and offers, from what Consilium found
// (src-tauri/src/ollama_down.rs). OllamaCard.tsx draws it.

const listed = (names) => names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;

/** The card's words and buttons. A button is offered only when it can work. */
export function ollamaCard(down) {
  const names = listed(down.ais.map((ai) => ai.name));
  const many = down.ais.length > 1;
  if (down.running) {
    return {
      title: "Ollama is running again",
      text: `${names} ${many ? "were" : "was"} switched off when it stopped.`,
      actions: [
        { id: "restart", label: `Turn ${many ? "them" : names} back on`, main: true },
        { id: "off", label: "Keep off" },
        { id: "diagnose", label: "Troubleshoot" },
      ],
    };
  }
  if (!down.installed) {
    return {
      title: "Ollama is not running",
      text: `${names} ${many ? "need" : "needs"} it, and Consilium cannot find its program on this computer.`,
      actions: [{ id: "diagnose", label: "Troubleshoot", main: true }, { id: "off", label: "Keep off" }],
    };
  }
  return {
    title: "Ollama has stopped",
    text: `${names} cannot answer until it runs again.`,
    actions: [
      { id: "restart", label: "Restart Ollama", main: true },
      { id: "off", label: "Keep off" },
      { id: "diagnose", label: "Troubleshoot" },
    ],
  };
}

/** The message that asks the council for help, with everything that was found. */
export function helpRequest(down, found) {
  return [
    `Ollama has stopped on this computer, so ${listed(down.ais.map((ai) => ai.name))} cannot answer. Find out why and tell me how to fix it.`,
    "",
    "What Consilium found:",
    ...found.facts.map(([label, value]) => `- ${label}: ${value}`),
    ...(found.log.length ? ["", "The last errors in Ollama's log:", "```text", ...found.log.map((line) => line.replaceAll("```", "'''")), "```"] : []),
  ].join("\n");
}
