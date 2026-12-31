// The Control Room itself: its button in the sidebar and the surface it opens. Its command in
// Ctrl/Cmd+K is the hub's own (hub.ts), so that it stands near the top of the list.
import { later } from "../../later";
import { defineFeature } from "../registry";
import { RoomButton } from "./RoomButton";
import "../kit/kit.css";
import "./control-room.css";

const ControlRoom = later(() => import("./ControlRoom").then((module) => module.ControlRoom));

export default defineFeature({
  id: "control-room",
  title: "Control Room",
  order: 0,
  slots: { "sidebar-foot": [{ id: "control-room", label: "Control Room", title: "", render: RoomButton }] },
  panels: { "control-room": ControlRoom },
  demoOpen: { param: "room", panel: "control-room" },
});
