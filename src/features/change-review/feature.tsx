// Reviews of every new change against rules written as data, and the two AIs that read a change as
// an attacker and as its defender. The engine's halves are change_review.rs and review_readers.rs.
import { later } from "../../later";
import { onSignal } from "../backend";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { reviewView } from "./api";
import { tileState } from "./findings.mjs";
import "./change-review.css";

const ChangeReviewPanel = later(() => import("./ChangeReviewPanel").then((module) => module.ChangeReviewPanel));

export default defineFeature({
  id: "change-review",
  title: "Change review",
  capabilities: [{
    id: "change_review", title: "Review every new change", pane: "council", needs: "a project folder that is a Git project", widens_ai: false,
    note: "Reads each new commit and the open work in your recent Git projects on this computer against rules, and says once in the chat what it finds. No model is asked and nothing is changed.",
  }, {
    id: "review_readers", title: "Red and blue readers", pane: "council", needs: "Review every new change, and two AIs that can answer", widens_ai: true,
    note: "After each new commit two AIs read it: one looks for what could go wrong, the other checks every point. The text of the change goes to their providers. At most 12 changes a day.",
  }],
  tiles: [{
    id: "change-review", station: "guard", order: 210, title: "Change review", keywords: "security policy compliance rules cwe red team blue team commit audit secrets",
    capability: "change_review", panel: "change-review",
    note: "Reads each new commit and the open work of your projects against rules, on this computer. Two AIs can read a change as well: one attacks it, one defends it.",
  }, {
    id: "review-readers", station: "guard", order: 211, title: "Red and blue readers", keywords: "attack defend security second opinion commit review",
    capability: "review_readers", panel: "change-review",
    note: "Two AIs read each new commit: one looks for what could go wrong, the other checks every point.",
  }],
  panels: { "change-review": ChangeReviewPanel },
  demoOpen: { param: "changereview", panel: "change-review" },
  start: () => {
    const look = () => void reviewView({ conversation: null }).then((view) => reportTile("change-review", tileState(view.reviews))).catch(() => reportTile("change-review", null));
    look();
    return onSignal("change_review/changed", look);
  },
});
