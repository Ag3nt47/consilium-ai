/** Bind the click to the reviewed candidate, or to a specific saved skill version. */
export function decision(item, action) {
  if (!item.token || !item.repo) return null;
  const restore = action === "restore";
  if (restore) {
    if (item.kind !== "skill" || !(item.previous > 0)) return null;
  } else if (item.state !== "review" || (action !== "approve" && action !== "skip")) return null;
  return { id: item.id, token: item.token, action, previous: restore ? item.previous : 0 };
}

/** Supply the app's side-by-side reader with the full text of both versions. Never
 * interpret a skill's contents as markup, patch headers or instructions. */
export function skillPatch(before, after) {
  const a = before.split("\n"), b = after.split("\n");
  const lines = ["diff --git a/SKILL.md b/SKILL.md", `@@ -1,${a.length} +1,${b.length} @@`];
  let i = 0, j = 0, endA = a.length, endB = b.length;
  while (i < endA && a[i] === b[j]) { lines.push(" " + a[i++]); j++; }
  while (endA > i && endB > j && a[endA - 1] === b[endB - 1]) { endA--; endB--; }

  // Align edits by the longest common subsequence. For very large rewrites, show
  // the entire changed span as a replacement to keep time and memory bounded.
  const width = endB - j + 1, size = width * (endA - i + 1);
  const at = (x, y) => (endA - x) * width + endB - y;
  if (size <= 1_000_000) {
    const matches = new Uint32Array(size);
    for (let x = endA - 1; x >= i; x--) {
      for (let y = endB - 1; y >= j; y--) {
        matches[at(x, y)] = a[x] === b[y] ? 1 + matches[at(x + 1, y + 1)]
          : Math.max(matches[at(x + 1, y)], matches[at(x, y + 1)]);
      }
    }
    while (i < endA && j < endB) {
      if (a[i] === b[j]) { lines.push(" " + a[i++]); j++; }
      else if (matches[at(i + 1, j)] >= matches[at(i, j + 1)]) lines.push("-" + a[i++]);
      else lines.push("+" + b[j++]);
    }
  }
  while (i < endA) lines.push("-" + a[i++]);
  while (j < endB) lines.push("+" + b[j++]);
  while (i < a.length) lines.push(" " + a[i++]);
  return lines.join("\n");
}
