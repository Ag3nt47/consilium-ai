import { Inflate } from "fflate";

const ARCHIVE_LIMIT = 10 * 1024 * 1024;
const XML_LIMIT = 4 * 1024 * 1024;
const CHAR_LIMIT = 1_000_000;
const DOCUMENT = "word/document.xml";
const STYLES = "word/styles.xml";
const utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
const namespaces = new Set([
  "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
  "http://purl.oclc.org/ooxml/wordprocessingml/main",
]);

function check(ok, message = "Invalid or unsupported DOCX file.") {
  if (!ok) throw new Error(message);
}

// Read the standard ZIP directory first. Never extract to disk or inflate unselected
// entries (pictures, embeddings, headers, comments and other metadata).
function parts(bytes) {
  check(bytes instanceof Uint8Array && bytes.length >= 22);
  check(bytes.length <= ARCHIVE_LIMIT, "DOCX file exceeds 10 MiB.");
  const zip = new DataView(bytes.buffer, bytes.byteOffset, bytes.length);
  const u16 = (at) => zip.getUint16(at, true);
  const u32 = (at) => zip.getUint32(at, true);
  let end = bytes.length - 22;
  const earliest = Math.max(0, end - 65535);
  while (end >= earliest && (u32(end) !== 0x06054b50 || end + 22 + u16(end + 20) !== bytes.length)) end--;
  check(end >= earliest && u32(end + 4) === 0);
  const entries = u16(end + 10);
  let at = u32(end + 16);
  const directory = at;
  check(entries > 0 && entries <= 2048 && u16(end + 8) === entries && at + u32(end + 12) === end);
  const selected = new Map();
  const names = new Set();
  const ranges = [];
  let total = 0;
  for (let i = 0; i < entries; ++i) {
    check(at + 46 <= end && u32(at) === 0x02014b50 && u16(at + 34) === 0);
    const flags = u16(at + 8), method = u16(at + 10), crc = u32(at + 16);
    const size = u32(at + 20), original = u32(at + 24), length = u16(at + 28), local = u32(at + 42);
    check(!(flags & ~0x080e) && (method === 0 || method === 8) && original !== 0xffffffff);
    check(length > 0 && length <= 1024 && local + 30 <= directory && u32(local) === 0x04034b50);
    check(u16(local + 6) === flags && u16(local + 8) === method && u16(local + 26) === length);
    const next = at + 46 + length + u16(at + 30) + u16(at + 32);
    const start = local + 30 + length + u16(local + 28);
    let stop = start + size;
    check(next <= end && stop <= directory && (method !== 0 || original === size));
    const name = utf8.decode(bytes.subarray(at + 46, at + 46 + length));
    check(name === utf8.decode(bytes.subarray(local + 30, local + 30 + length)) && !names.has(name));
    check(!name.startsWith("/") && !name.includes("\\") && !name.includes("\0") &&
      !name.split("/").some((part) => part === "." || part === ".."));
    names.add(name);
    if (flags & 8) {
      // A streaming ZIP writer can place the CRC and sizes after the compressed data.
      if (u32(stop) === 0x08074b50) stop += 4;
      check(stop + 12 <= directory && u32(stop) === crc && u32(stop + 4) === size && u32(stop + 8) === original);
      stop += 12;
    } else {
      check(u32(local + 14) === crc && u32(local + 18) === size && u32(local + 22) === original);
    }
    ranges.push([local, stop]);
    if (name === DOCUMENT || name === STYLES) {
      total += original;
      check(total <= XML_LIMIT, "DOCX text and styles exceed 4 MiB of XML.");
      selected.set(name, { packed: bytes.subarray(start, start + size), method, original, crc });
    }
    at = next;
  }
  check(at === end && selected.has(DOCUMENT));
  ranges.sort(([a], [b]) => a - b);
  check(ranges.every(([start], i) => start === (i ? ranges[i - 1][1] : 0)) && ranges.at(-1)[1] === directory);
  return selected;
}

const crcTable = Uint32Array.from({ length: 256 }, (_, value) => {
  for (let i = 0; i < 8; i++) value = (value >>> 1) ^ ((value & 1) ? 0xedb88320 : 0);
  return value;
});

function unpack({ packed, method, original, crc }) {
  const result = new Uint8Array(original);
  let written = 0;
  const accept = (chunk) => {
    check(chunk.length <= original - written, "DOCX expands past its declared size.");
    result.set(chunk, written);
    written += chunk.length;
  };
  if (!method) accept(packed);
  else {
    // Small input slices bound the output produced between checks even if size fields lie.
    const stream = new Inflate(accept);
    for (let at = 0; at < packed.length; at += 1024) {
      stream.push(packed.subarray(at, at + 1024), at + 1024 >= packed.length);
    }
  }
  let actual = 0xffffffff;
  for (const byte of result) actual = crcTable[(actual ^ byte) & 255] ^ (actual >>> 8);
  check(written === original && (~actual >>> 0) === crc, "Damaged DOCX text.");
  return utf8.decode(result).replace(/^\uFEFF/, "");
}

function xml(part, rootName) {
  const text = unpack(part);
  // Parse only inert XML. Never process DTDs, stylesheets, relationships or linked objects.
  check(!/<!DOCTYPE|<!ENTITY|<\?(?!xml\s)/i.test(text), "Unsupported declarations in Word XML.");
  let tags = 0;
  for (const char of text) if (char === "<") check(++tags <= 250_000, "Word XML is too complex.");
  const doc = new DOMParser().parseFromString(text, "application/xml");
  const root = doc.documentElement;
  check(root && namespaces.has(root.namespaceURI) && root.localName === rootName &&
    !doc.doctype && !doc.getElementsByTagNameNS("*", "parsererror").length, "Malformed Word XML.");
  return root;
}

function child(parent, name) {
  if (!parent) return null;
  for (const el of parent.children) {
    if (el.namespaceURI === parent.namespaceURI && el.localName === name) return el;
  }
  return null;
}

const attr = (el, name) => el?.getAttributeNS(el.namespaceURI, name);
const enabled = (value) => !["0", "false", "off"].includes(value);
function hidden(props) {
  if (!props) return false;
  for (const flag of ["vanish", "webHidden", "specVanish"]) {
    const node = child(props, flag);
    if (node && enabled(attr(node, "val"))) return true;
  }
  return false;
}

// Recognize hidden formatting inherited through named styles as well as direct run flags.
function visibility(styles) {
  const byId = new Map(), defaults = new Map();
  const base = child(child(styles, "docDefaults"), "rPrDefault");
  const hiddenDefault = hidden(child(base, "rPr"));
  for (const style of styles?.children ?? []) {
    if (style.namespaceURI !== styles.namespaceURI || style.localName !== "style") continue;
    const id = attr(style, "styleId");
    check(id && !byId.has(id));
    byId.set(id, { hidden: hidden(child(style, "rPr")), parent: attr(child(style, "basedOn"), "val") });
    if (attr(style, "default") && enabled(attr(style, "default"))) defaults.set(attr(style, "type"), id);
  }
  return (props, type, name) => {
    if (hiddenDefault || hidden(props)) return true;
    let id = attr(child(props, name), "val") || defaults.get(type);
    for (let depth = 0; byId.has(id); ++depth) {
      check(depth < 64, "Invalid Word style inheritance.");
      const style = byId.get(id);
      if (style.hidden) return true;
      id = style.parent;
    }
    return false;
  };
}

const containers = new Set(["body", "tbl", "tr", "tc", "p", "r", "hyperlink", "sdt", "sdtContent",
  "smartTag", "customXml", "ins", "moveTo", "fldSimple"]);

/** Read only paragraph text under the Word body, including paragraphs in table cells. */
export async function wordParagraphs(bytes) {
  const archive = parts(bytes);
  const document = xml(archive.get(DOCUMENT), "document");
  const styles = archive.has(STYLES) ? xml(archive.get(STYLES), "styles") : null;
  check(!styles || styles.namespaceURI === document.namespaceURI);
  const invisible = visibility(styles);
  const body = child(document, "body");
  check(body && document.getElementsByTagNameNS(document.namespaceURI, "body").length === 1);
  const result = [];
  let chars = 0;
  function visit(el, paragraph, depth) {
    check(depth < 128, "Word document is nested too deeply.");
    if (el.namespaceURI !== document.namespaceURI) return;
    const name = el.localName;
    if (name === "p") {
      check(!paragraph);
      if (invisible(child(el, "pPr"), "paragraph", "pStyle")) return;
      paragraph = [];
    } else if (name === "r") {
      if (!paragraph || invisible(child(el, "rPr"), "character", "rStyle")) return;
    } else if (name === "tbl" && invisible(child(el, "tblPr"), "table", "tblStyle")) return;
    else if (name === "tr" && child(child(el, "trPr"), "del")) return;
    else if (name === "tc" && child(child(el, "tcPr"), "cellDel")) return;
    if (!containers.has(name)) {
      // Skip entire unknown subtrees, including deleted/moved-from runs, properties,
      // field instructions, drawings, OLE objects and alternate markup.
      if (!paragraph || el.parentElement?.localName !== "r") return;
      const text = name === "t" ? el.textContent : name === "tab" ? "\t" : name === "br" || name === "cr" ? "\n" : "";
      check(name !== "t" || !el.childElementCount);
      chars += text.length;
      check(chars <= CHAR_LIMIT, "DOCX text exceeds one million characters.");
      if (text) paragraph.push(text);
      return;
    }
    for (const node of el.children) visit(node, paragraph, depth + 1);
    if (name === "p") {
      const text = paragraph.join("").trim();
      if (text) result.push(text);
    }
  }
  visit(body, null, 0);
  return result;
}
