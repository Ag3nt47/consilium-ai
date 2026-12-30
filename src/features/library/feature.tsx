// The search of project files, Obsidian vaults and the same folders on linked computers. The
// reading and ranking are the engine's (library.rs, peer_library.rs); here are its window and tiles.
import "./library.css";
import { later } from "../../later";
import { defineFeature } from "../registry";

const LibraryPanel = later(() => import("./LibraryPanel").then((module) => module.LibraryPanel));
const VaultPanel = later(() => import("./LibraryPanel").then((module) => module.VaultPanel));

export default defineFeature({
  id: "library",
  title: "Search project files and notes",
  capabilities: [{
    id: "library", title: "Search project files and notes",
    note: "Finds the passages of the project's files, or of an Obsidian vault you add, that a question is about, and names the file and lines of each. Nothing is given to an AI by this switch.",
    pane: "tools", needs: "", widens_ai: false,
  }, {
    id: "library_passages", title: "Give the AIs passages that fit",
    note: "Looks up each new message in the project's files and in the vaults you ticked, and adds the passages that fit to what the AIs are told, with their file and lines. Cloud AIs then receive them too.",
    pane: "tools", needs: "", widens_ai: true,
  }, {
    id: "library_linked", title: "Search linked computers too",
    note: "Your search also asks your linked computers, and they may search the folders you tick here. The same passage on two computers is shown once. No AI is given anything by this switch.",
    pane: "connections", needs: "Linked computers with this switch on", widens_ai: false,
  }],
  tiles: [{
    id: "library", station: "know", order: 60, title: "Search project files", keywords: "retrieval rag citation passage code documents find lines", capability: "library", panel: "library",
    note: "Ask what a file says and get the passages that answer it, each with its file and lines.",
  }, {
    id: "library-vault", station: "know", order: 61, title: "Search an Obsidian vault", keywords: "notes markdown tags backlinks second brain", capability: "library", panel: "library-vault",
    note: "Search your notes by words, meaning, tag or path, see what links to them, and open them in Obsidian.",
  }, {
    id: "library-passages", station: "know", order: 62, title: "Passages for the AIs", keywords: "retrieval rag context citations", capability: "library_passages", panel: "library", openLabel: "Choose folders",
    note: "The AIs are given the passages that fit your newest message, with their source, so they can quote it instead of guessing.",
  }, {
    id: "library-linked", station: "reach", order: 60, title: "Search across linked computers", keywords: "distributed retrieval peers duplicate compare copies", capability: "library_linked", panel: "library",
    note: "One search over the folders ticked on each of your computers. The same passage is shown once, and two copies of a folder can be compared.",
  }],
  panels: { "library": LibraryPanel, "library-vault": VaultPanel },
  demoOpen: { param: "library", panel: "library" },
});
