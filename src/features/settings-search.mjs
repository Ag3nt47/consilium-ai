// Finds a setting by any words of its label or of the sentence that explains it.
import { searchScore } from "./tiles.mjs";

const MOST = 40;

/** The places that answer the words, best first, each label of a pane once. */
export function findSettings(query, places) {
  const seen = new Set(), words = query.trim().split(/\s+/);
  return places.map((place, index) => ({ place, index, score: searchScore(query, { title: place.label, keywords: place.paneTitle, note: place.more }) }))
    // The name of its pane helps, but alone it does not make a setting an answer, or "tools" would list a whole pane.
    .filter(({ place, score }) => score > 0 && words.some((word) => searchScore(word, { title: place.label, note: place.more }) > 0))
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .filter(({ place }) => { const key = `${place.pane}\n${place.label}`; if (seen.has(key)) return false; seen.add(key); return true; })
    .slice(0, MOST).map(({ place }) => place);
}
