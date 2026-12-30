// Three more kinds of card, and cards that are drawn while an AI is still writing them.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./more-cards.css";

const MoreCardsPanel = later(() => import("./MoreCardsPanel").then((module) => module.MoreCardsPanel));

export default defineFeature({
  id: "more-cards",
  title: "More cards",
  capabilities: [
    { id: "more_cards", title: "Decision, heat map and network cards", pane: "council", needs: "", widens_ai: false,
      note: "Tells the AIs about three more kinds of card: options you weigh yourself, numbers in a coloured grid, and things joined by arrows. A card like this is drawn with or without the switch." },
    { id: "live_cards", title: "Draw a card while it is being written", pane: "appearance", needs: "Live replies, and an AI that sends its answer in pieces", widens_ai: false,
      note: "Shows a card growing in the draft of an answer instead of the words “Drawing a card”. Nothing in it can be pressed until the message is finished. Models, films, maps and diagrams still wait for the end." },
  ],
  tiles: [
    { id: "more-cards", station: "direct", order: 57, title: "Decision, heat map and network cards", keywords: "widget kinds weigh options grid graph",
      capability: "more_cards", panel: "more-cards", openLabel: "Examples",
      note: "Three more ways for the AIs to show you something, with an example of each." },
    { id: "live-cards", station: "direct", order: 58, title: "Cards as they are written", keywords: "widget stream live draft",
      capability: "live_cards", panel: "more-cards", openLabel: "Try it",
      note: "A card fills in piece by piece while the AI is still writing it." },
  ],
  panels: { "more-cards": MoreCardsPanel },
  demoOpen: { param: "morecards", panel: "more-cards" },
});
