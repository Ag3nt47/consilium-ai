// Linked computers as one pool: how each is doing, and moving a local AI's answer to one that is
// doing better. The engine's half is mesh.rs and device_power.rs.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./mesh.css";

const MeshPanel = later(() => import("./MeshPanel").then((module) => module.MeshPanel));

export default defineFeature({
  id: "mesh",
  title: "Linked computers at work",
  capabilities: [{
    id: "device_power", title: "Tell linked computers how this one is doing",
    note: "Sends battery level, power source, heat and graphics memory to the computers you linked, a few words every second or two while they are connected. They show it, and use it to decide where a local AI should answer.",
    pane: "connections", needs: "A linked computer", widens_ai: false,
  }, {
    id: "mesh_lend", title: "Take local AI work from linked computers",
    note: "A linked computer that is hot, low on battery or busy may have a local AI on this computer write an answer. One at a time, and never while this computer is hot or low on battery itself.",
    pane: "connections", needs: "A linked computer with the same local AI and model", widens_ai: false,
  }, {
    id: "mesh_route", title: "Move local AI work away when this computer is strained",
    note: "While this computer is hot, low on battery or already answering, a local AI's next answer is written on a linked computer that agreed to take work. The conversation text it needs goes there over the encrypted link. A computer you chose yourself for a model is always used.",
    pane: "connections", needs: "A linked computer that has the same local AI and takes work", widens_ai: false,
  }],
  tiles: [{
    id: "mesh", station: "local", order: 60, title: "Linked computers at work", keywords: "mesh battery heat temperature power gpu graphics memory pool route lend laptop",
    capability: "mesh_route", panel: "mesh",
    note: "Battery, heat and graphics memory of each linked computer, and which of them write a local AI's answers when this one is strained.",
  }, {
    id: "mesh-lend", station: "local", order: 61, title: "Take work from linked computers", keywords: "mesh lend pool borrow gpu",
    capability: "mesh_lend", panel: "mesh",
    note: "A strained linked computer may have a local AI here write an answer, one at a time.",
  }, {
    id: "device-power", station: "local", order: 62, title: "Tell how this computer is doing", keywords: "battery heat temperature power graphics memory share",
    capability: "device_power", panel: "mesh",
    note: "Your linked computers see the battery, heat and graphics memory of this one while they are connected.",
  }],
  panels: { "mesh": MeshPanel },
  demoOpen: { param: "mesh", panel: "mesh" },
});
