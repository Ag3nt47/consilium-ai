// The breaker for ordinary chats: it stops AIs that go round in circles, and offers the way back
// to an earlier state of the files (src-tauri/src/oscillation.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";

const LoopBreakerPanel = later(() => import("./LoopBreakerPanel").then((module) => module.LoopBreakerPanel));

export default defineFeature({
  id: "loop-breaker",
  title: "Loop breaker",
  capabilities: [{
    id: "chat_breaker", title: "Stop AIs that go round in circles", pane: "council", needs: "", widens_ai: false,
    note: "Stops the AIs in a chat when the project's files are the same for the third time, when one command keeps failing the same way, or when an AI repeats itself. It says what keeps changing, and you can go back to an earlier state of the files. After each answer it saves the state of the project as a restore point in its Git folder.",
  }],
  tiles: [{
    id: "loop-breaker", station: "guard", order: 30, title: "Loop breaker", keywords: "oscillation circles rollback undo restore flip flop circuit",
    capability: "chat_breaker", panel: "loop-breaker",
    note: "Stops AIs that keep undoing each other's work or repeat what fails, and shows the way back.",
  }],
  panels: { "loop-breaker": LoopBreakerPanel },
  demoOpen: { param: "loopbreaker", panel: "loop-breaker" },
});
