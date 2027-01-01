// What the search of files says about its results, apart from the drawing of them.

const NARROWS = /^(?:tag|path):/i;
/** The words of a question that a result can show, in small letters, longest first. */
export function askedWords(query) {
  const words = String(query).split(/\s+/).filter((word) => word && !NARROWS.test(word)).flatMap((word) => word.toLowerCase().split(/[^\p{L}\p{N}]+/u))
    .filter((word) => word.length > 2 && !["the", "and", "for", "are", "was", "what", "how", "does", "where", "which", "with", "that", "this", "from"].includes(word));
  return [...new Set(words)].sort((a, b) => b.length - a.length);
}

/** `text` in parts, those that hold a word of the question marked. Joined they are `text` again. */
export function marked(text, query) {
  const words = askedWords(query).map((word) => (word.length > 3 && word.endsWith("s") ? word.slice(0, -1) : word));
  if (!words.length) return [{ text, hit: false }];
  const find = new RegExp(`(${words.map((word) => word.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&")).join("|")})`, "giu");
  return text.split(find).map((part, at) => ({ text: part, hit: at % 2 === 1 })).filter((part) => part.text);
}

/** Where a passage stands, as it is written in a message. */
export const citation = (hit) => `${hit.path}:${hit.start}${hit.end > hit.start ? `-${hit.end}` : ""}`;

/** The passage and its source, ready for the message box. */
export function quoted(hit, place = "") {
  const longest = Math.max(2, ...[...hit.text.matchAll(/`{3,}/g)].map(([run]) => run.length));
  const fence = "`".repeat(longest + 1);
  return `From ${citation(hit)}${place ? ` (${place})` : ""}:\n${fence}text\n${hit.text}\n${fence}\n`;
}

const some = (count, one, many = `${one}s`) => `${count.toLocaleString("en-US")} ${count === 1 ? one : many}`;
/** What was searched, and what was not. */
export function searched({ files, passages, left_out: out }) {
  const without = [
    out.large && `${some(out.large, "file")} too large or generated`,
    out.private && `${some(out.private, "file")} named like ${out.private === 1 ? "one that holds" : "ones that hold"} passwords or keys`,
    out.beyond && `${some(out.beyond, "file")} beyond the most one folder may have`,
  ].filter(Boolean);
  return `${some(passages, "passage")} in ${some(files, "file")}.${without.length ? ` Not looked into: ${without.join(", ")}.` : ""}`;
}

/** How results are found right now, in one sentence. */
export function method(model) {
  if (!model.model) return "Found by the words in them. Choose a model for Search by meaning, and passages that say the same in other words are found too.";
  if (model.problem) return `Found by the words in them. ${model.model} could not be used: ${model.problem}`;
  if (!model.kept) return `Found by the words in them. ${model.model} is still to read the files.`;
  return `Found by words and by meaning, with ${model.model} on this computer. It has read ${some(model.kept, "passage")}.`;
}

export function comparison({ same, differ, only_here: here, only_there: there }) {
  if (!differ && !here && !there) return same ? `Indexed text matches after normalizing whitespace (${some(same, "file")}).` : "There are no files to compare.";
  return [`${some(same, "text match", "text matches")} after normalizing whitespace`, differ && `${some(differ, "differs", "differ")}`, here && `${some(here, "is", "are")} only here`, there && `${some(there, "is", "are")} only there`].filter(Boolean).join(", ").concat(".");
}

/** Summarize the union of indexed paths, including differences beyond the display cap. */
export function comparisonCoverage(found) {
  const total = found.same + found.differ + found.only_here + found.only_there;
  if (!total) return "";
  const differences = total - found.same;
  const listed = found.changed.length + found.here.length + found.there.length;
  const coverage = `${some(total, "indexed path")} across both copies.`;
  return differences ? `${coverage} Showing ${listed} of ${differences} differences.` : coverage;
}
