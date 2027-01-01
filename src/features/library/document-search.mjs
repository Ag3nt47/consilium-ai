// Only explicitly selected documents enter this temporary index. It has no persistence,
// project discovery, provider access or linked-computer request path.
const fileLimit = 10 * 1024 * 1024;
const safeName = (name) => name.replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069`]/gu, " ").trim();
export function checkDocuments(files) {
  if (!files.length || files.length > 8) throw Error("Choose one to eight PDF or DOCX files.");
  let bytes = 0;
  const names = new Set();
  for (const file of files) {
    const name = safeName(file.name).normalize("NFKC").toLowerCase();
    if (!/\.(pdf|docx)$/.test(name) || /[/\\]/.test(name)) throw Error("Choose PDF or DOCX files only.");
    if (names.has(name)) throw Error("Choose files with distinct names so citations are unambiguous.");
    if (!file.size || file.size > fileLimit) throw Error("Each file must contain data and be at most 10 MiB.");
    names.add(name);
    bytes += file.size;
  }
  if (bytes > 25 * 1024 * 1024) throw Error("Choose at most 25 MiB in total.");
}

export function passages(name, blocks) {
  const kind = /\.pdf$/i.test(name) ? "page" : "paragraph";
  const rows = [];
  let size = 0;
  for (let i = 0; i < blocks.length; i++) {
    const content = blocks[i].replace(/\s+/gu, " ").trim();
    size += content.length;
    if (size > 1_000_000) throw Error("This file exceeds the one-million-character search limit.");
    for (let start = 0; start < content.length;) {
      // Overlap adjacent passages to preserve phrases near the boundary.
      let end = Math.min(start + 1200, content.length);
      if (end < content.length && /[\ud800-\udbff]/.test(content[end - 1])) end--;
      rows.push({ name: safeName(name), kind, number: i + 1, offset: start, text: content.slice(start, end) });
      if (rows.length > 10000) throw Error("This file exceeds 10,000 passages.");
      if (end === content.length) break;
      start = end - 120;
      if (/[\udc00-\udfff]/.test(content[start])) start--;
    }
  }
  if (!rows.length) throw Error("No readable text found. Scanned images need OCR first.");
  return rows;
}

const normalized = (s) => s.normalize("NFKC").toLowerCase();
export function findDocuments(rows, query) {
  const phrase = normalized(query.trim().slice(0, 160)).replace(/\s+/gu, " ");
  if (!phrase) return [];
  const terms = [...new Set(phrase.split(" "))];
  const hits = [];
  for (const row of rows) {
    const text = normalized(row.text);
    if (!terms.every((term) => text.includes(term))) continue;
    const score = (text.includes(phrase) ? 2 : 0) + terms.length / (terms.length + text.length);
    hits.push({ row, score });
  }
  return hits.sort((a, b) => b.score - a.score).map((hit) => hit.row);
}

export const documentCitation = (row) => row.name + ", " + row.kind + " " + row.number + (row.offset ? " (continued)" : "");
export function documentQuote(row) {
  const longest = Math.max(2, ...Array.from(row.text.matchAll(/`{3,}/g), ([run]) => run.length));
  const fence = "`".repeat(longest + 1);
  return "From " + documentCitation(row) + "\n" + fence + "text\n" + row.text + "\n" + fence + "\n";
}
