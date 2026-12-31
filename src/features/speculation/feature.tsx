// Speculative decoding for local models started with llama.cpp (speculation.rs).
import "./speculation.css";
import { later } from "../../later";
import { defineFeature } from "../registry";

const Panel = later(() => import("./Panel").then((module) => module.Panel));

export default defineFeature({
  id: "speculation",
  title: "Guess ahead",
  capabilities: [{
    id: "speculation", title: "Faster local answers by guessing ahead",
    note: "Sets speculative decoding for local models that Consilium starts with llama.cpp: the server guesses the next words and the model checks them together. The answer stays the model's own. Measure whether it is faster here.",
    pane: "application", needs: "A local model started by llama.cpp's llama-server", widens_ai: false,
  }],
  tiles: [{
    id: "speculation", station: "local", order: 60, title: "Guess ahead", keywords: "speculative decoding draft model llama.cpp faster tokens per second speed", capability: "speculation", panel: "speculation",
    note: "Speculative decoding for llama.cpp models: choose how the server guesses and measure what it brings.",
  }],
  panels: { "speculation": Panel },
  demoOpen: { param: "speculation", panel: "speculation" },
});
