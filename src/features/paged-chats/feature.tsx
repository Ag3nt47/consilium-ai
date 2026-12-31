// A long conversation opens with its newest messages. The engine's half is log_pages.rs, and
// App.tsx opens conversations with `openInParts`.
import { defineFeature } from "../registry";

export default defineFeature({
  id: "paged-chats",
  title: "Open long conversations in parts",
  capabilities: [{
    id: "paged_chats", title: "Open long conversations in parts",
    note: "The newest messages of a conversation appear first, and the older ones follow a moment later. Without it a conversation appears once all of it is read. Nothing is saved differently.",
    pane: "application", needs: "", widens_ai: false,
  }],
});
