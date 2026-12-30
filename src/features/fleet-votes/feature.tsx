// One question, one ballot from each linked computer. The engine's half is fleet_votes.rs.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./fleet-votes.css";

const VotesPanel = later(() => import("./VotesPanel").then((module) => module.VotesPanel));

export default defineFeature({
  id: "fleet-votes",
  title: "Votes among linked computers",
  capabilities: [{
    id: "fleet_votes", title: "Votes among linked computers",
    note: "You ask one question with a few answers, and one AI on each computer that takes part gives a ballot with a reason. It also lets linked computers ask an AI on this one. Each ballot counts against that AI's plan. An answer needs more than half of all computers asked.",
    pane: "council", needs: "A linked computer with this turned on too", widens_ai: false,
  }],
  tiles: [{
    id: "fleet-votes", station: "reach", order: 60, title: "Votes among linked computers", keywords: "fleet consensus ballot majority poll decide quorum",
    capability: "fleet_votes", panel: "fleet-votes",
    note: "Ask one question, and one AI on each linked computer gives a ballot with its reason. More than half of all computers have to agree.",
  }],
  panels: { "fleet-votes": VotesPanel },
  demoOpen: { param: "fleetvotes", panel: "fleet-votes" },
});
