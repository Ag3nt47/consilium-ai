// How long a new version takes from the commit to the running app (release_times.rs, timing.mjs).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./release-times.css";

const ReleaseTimesPanel = later(() => import("./ReleaseTimesPanel").then((module) => module.ReleaseTimesPanel));

export default defineFeature({
  id: "release-times",
  title: "Release and update times",
  capabilities: [{
    id: "release_times",
    title: "Measure how long updates take",
    note: "Notes on this computer when each update was found, loaded, installed and first ran. Release times at GitHub are read with your own login when you press the button. Nothing is sent anywhere.",
    pane: "application",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "release-times", station: "measure", order: 66, title: "Release and update times", keywords: "download install relaunch build queue cache github actions speed",
    capability: "release_times", panel: "release-times",
    note: "Shows where the time goes between a change and the new version running here.",
  }],
  panels: { "release-times": ReleaseTimesPanel },
  demoOpen: { param: "releasetimes", panel: "release-times" },
});
