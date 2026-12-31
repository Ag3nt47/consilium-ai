// Turns a Git patch into rows with the old line on the left and the new one on the right.

const unquote = (path) => path.replace(/^"|"$/g, "").replace(/^[ab]\//, "");

/**
 * The files of a patch: `{ path, from, how, added, removed, rows }`. A row is
 * `{ left, right }` with `{ n, text }` or null on either side, or `{ gap: "..." }` between hunks.
 */
export function filesOf(patch) {
  const files = [];
  let file = null;
  let left = 0;
  let right = 0;
  let inHunk = false;
  let gone = [];
  let come = [];
  const pair = () => {
    for (let at = 0; at < Math.max(gone.length, come.length); at++) file.rows.push({ left: gone[at] ?? null, right: come[at] ?? null });
    gone = [];
    come = [];
  };
  for (const line of patch.split("\n")) {
    if (line.startsWith("diff --git ")) {
      if (file) pair();
      file = { path: line.slice(line.lastIndexOf(" b/") + 3).replace(/"$/, ""), from: null, how: "changed", added: 0, removed: 0, rows: [] };
      files.push(file);
      inHunk = false;
      continue;
    }
    if (!file) continue;
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(line);
    if (hunk) {
      pair();
      if (file.rows.length || hunk[1] > 1) file.rows.push({ gap: hunk[3] });
      left = Number(hunk[1]);
      right = Number(hunk[2]);
      inHunk = true;
    } else if (!inHunk) {
      // Before the first hunk: what happened to the file as a whole.
      if (line.startsWith("new file")) file.how = "added";
      else if (line.startsWith("deleted file")) file.how = "deleted";
      else if (line.startsWith("rename from ")) { file.how = "renamed"; file.from = unquote(line.slice(12)); }
      else if (line.startsWith("rename to ")) file.path = unquote(line.slice(10));
      else if (line.startsWith("+++ b/") || line.startsWith('+++ "b/')) file.path = unquote(line.slice(4).replace(/\t$/, ""));
      else if (line.startsWith("Binary files ")) file.rows.push({ gap: "Not text, so it is not shown." });
    } else if (line.startsWith("-")) {
      if (come.length) pair();
      gone.push({ n: left++, text: line.slice(1) });
      file.removed++;
    } else if (line.startsWith("+")) {
      come.push({ n: right++, text: line.slice(1) });
      file.added++;
    } else if (line.startsWith(" ") || line === "") {
      pair();
      // The patch ends with an empty line that is no line of the file.
      if (line !== "") file.rows.push({ left: { n: left++, text: line.slice(1) }, right: { n: right++, text: line.slice(1) } });
    }
    // "\ No newline at end of file" says nothing a reader needs.
  }
  if (file) pair();
  return files;
}
