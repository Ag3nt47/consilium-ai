export const MATERIAL_LANGUAGES = new Set(["material", "strata"]);
export const MAX_MATERIAL_BYTES = 256 * 1024;

const FORMATS = new Set(["html", "svg", "markdown", "json", "text"]);
const EXTENSIONS = { html: "html", svg: "svg", markdown: "md", json: "json", text: "txt" };
const MIME_TYPES = {
  html: "text/html;charset=utf-8",
  svg: "image/svg+xml;charset=utf-8",
  markdown: "text/markdown;charset=utf-8",
  json: "application/json;charset=utf-8",
  text: "text/plain;charset=utf-8",
};
const SVG_NAMESPACE = "http://www.w3.org/2000/svg";
const XML_NAMESPACE = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NAMESPACE = "http://www.w3.org/2000/xmlns/";

const CSP = "default-src 'none'; img-src data: blob:; media-src data: blob:; style-src 'unsafe-inline'; font-src data:; script-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'";

export function isMaterialLanguage(language) {
  return MATERIAL_LANGUAGES.has(String(language ?? "").toLowerCase());
}

function utf8Bytes(value) {
  return new TextEncoder().encode(value).byteLength;
}

function cleanTitle(value) {
  if (typeof value !== "string") return null;
  const title = value.replace(/[\u0000-\u001f\u007f]/g, " ").replace(/\s+/g, " ").trim();
  return title && title.length <= 80 ? title : null;
}

function safeFilename(value, title, format) {
  const extension = EXTENSIONS[format];
  const source = typeof value === "string" && value.trim() ? value.trim() : title;
  const stem = source
    .replace(/\.[a-z0-9]{1,8}$/i, "")
    .normalize("NFKD")
    .replace(/[^a-zA-Z0-9._-]+/g, "-")
    .replace(/^[-_.]+|[-_.]+$/g, "")
    .slice(0, 80) || "consilium-material";
  return `${stem}.${extension}`;
}

function hasOnlySafeCssUrls(content, format) {
  const marker = /url\s*\(/gi;
  for (let match = marker.exec(content); match; match = marker.exec(content)) {
    const end = content.indexOf(")", marker.lastIndex);
    if (end < 0) return false;
    let value = content.slice(marker.lastIndex, end).trim();
    if ((value.startsWith('"') && value.endsWith('"')) || (value.startsWith("'") && value.endsWith("'"))) {
      value = value.slice(1, -1).trim();
    }
    if (/\\/.test(value)) return false;
    const local = /^#[a-z_][\w:.-]*$/i.test(value);
    const embedded = /^data:image\/(?:png|jpeg|gif|webp);base64,[a-z0-9+/]+=*$/i.test(value);
    if (!local && (format === "svg" || !embedded)) return false;
    marker.lastIndex = end + 1;
  }
  return true;
}

function validXmlCodePoint(point) {
  return point === 0x9 || point === 0xa || point === 0xd ||
    (point >= 0x20 && point <= 0xd7ff) ||
    (point >= 0xe000 && point <= 0xfffd) ||
    (point >= 0x10000 && point <= 0x10ffff);
}

function validXmlEntities(value) {
  for (const char of value) {
    if (!validXmlCodePoint(char.codePointAt(0))) return false;
  }
  for (let index = value.indexOf("&"); index >= 0; index = value.indexOf("&", index + 1)) {
    const entity = value.slice(index).match(/^&(amp|lt|gt|quot|apos|#([0-9]+)|#x([0-9a-f]+));/i);
    if (!entity) return false;
    if (entity[2] || entity[3]) {
      const point = Number.parseInt(entity[2] || entity[3], entity[2] ? 10 : 16);
      if (!validXmlCodePoint(point)) return false;
    }
    index += entity[0].length - 1;
  }
  return true;
}

function decodeXmlEntities(value) {
  const named = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
  return value.replace(/&(amp|lt|gt|quot|apos|#([0-9]+)|#x([0-9a-f]+));/gi, (_, entity, decimal, hex) => {
    if (decimal || hex) return String.fromCodePoint(Number.parseInt(decimal || hex, decimal ? 10 : 16));
    return named[entity.toLowerCase()];
  });
}

function validXmlAttributes(source) {
  const attributes = new Map();
  let index = 0;
  while (index < source.length) {
    const whitespace = source.slice(index).match(/^\s+/);
    if (!whitespace) return null;
    index += whitespace[0].length;
    if (index === source.length) return attributes;
    const name = source.slice(index).match(/^[a-z_][a-z0-9_.-]*(?::[a-z_][a-z0-9_.-]*)?/i);
    if (!name || attributes.has(name[0])) return null;
    index += name[0].length;
    index += source.slice(index).match(/^\s*/)[0].length;
    if (source[index] !== "=") return null;
    index += 1;
    index += source.slice(index).match(/^\s*/)[0].length;
    const quote = source[index];
    if (quote !== '"' && quote !== "'") return null;
    const end = source.indexOf(quote, index + 1);
    const value = source.slice(index + 1, end);
    if (end < 0 || value.includes("<")) return null;
    attributes.set(name[0], decodeXmlEntities(value));
    index = end + 1;
  }
  return attributes;
}

function xmlNamespaces(parent, attributes) {
  const namespaces = new Map(parent ?? [["xml", XML_NAMESPACE]]);
  for (const [name, value] of attributes) {
    if (name === "xmlns") {
      if (value === XML_NAMESPACE || value === XMLNS_NAMESPACE) return null;
      namespaces.set("", value);
    } else if (name.startsWith("xmlns:")) {
      const prefix = name.slice(6);
      if (!prefix || prefix === "xmlns" || !value) return null;
      if ((prefix === "xml") !== (value === XML_NAMESPACE)) return null;
      if (value === XMLNS_NAMESPACE) return null;
      namespaces.set(prefix, value);
    }
  }
  const expanded = new Set();
  for (const name of attributes.keys()) {
    if (name === "xmlns" || name.startsWith("xmlns:")) continue;
    const colon = name.indexOf(":");
    const prefix = colon >= 0 ? name.slice(0, colon) : "";
    if (colon >= 0 && !namespaces.has(prefix)) return null;
    const key = colon >= 0 ? `${namespaces.get(prefix)}|${name.slice(colon + 1)}` : `|${name}`;
    if (expanded.has(key)) return null;
    expanded.add(key);
  }
  return namespaces;
}

/** Validate the XML shape without a browser DOM or an executable XML parser. */
function validStandaloneSvg(content) {
  const source = content.trim();
  if (!validXmlEntities(source) || source.includes("]]>") || /<!|<\?/i.test(source)) return false;
  const stack = [];
  let rootSeen = false;
  let rootClosed = false;
  let index = 0;
  while (index < source.length) {
    const start = source.indexOf("<", index);
    const text = source.slice(index, start < 0 ? source.length : start);
    if (stack.length === 0 && text.trim()) return false;
    if (start < 0) break;

    let quote = null;
    let end = start + 1;
    for (; end < source.length; end += 1) {
      const char = source[end];
      if (quote) {
        if (char === quote) quote = null;
      } else if (char === '"' || char === "'") {
        quote = char;
      } else if (char === ">") {
        break;
      }
    }
    if (end === source.length || quote) return false;

    const body = source.slice(start + 1, end);
    if (body.startsWith("/")) {
      const closing = body.match(/^\/([a-z_][a-z0-9_.-]*)\s*$/i);
      if (!closing || stack.pop()?.name !== closing[1]) return false;
      if (stack.length === 0) rootClosed = true;
    } else {
      if (rootClosed) return false;
      const selfClosing = /\/\s*$/.test(body);
      const opening = (selfClosing ? body.replace(/\/\s*$/, "") : body)
        .match(/^([a-z_][a-z0-9_.-]*)([\s\S]*)$/i);
      if (!opening) return false;
      const attributes = validXmlAttributes(opening[2]);
      if (!attributes) return false;
      const namespaces = xmlNamespaces(stack.at(-1)?.namespaces, attributes);
      if (!namespaces || namespaces.get("") !== SVG_NAMESPACE) return false;
      if (!rootSeen) {
        if (opening[1] !== "svg" || attributes.get("xmlns") !== SVG_NAMESPACE) return false;
        rootSeen = true;
      } else if (stack.length === 0) {
        return false;
      }
      if (selfClosing) {
        if (stack.length === 0) rootClosed = true;
      } else {
        stack.push({ name: opening[1], namespaces });
      }
    }
    index = end + 1;
  }
  return rootSeen && rootClosed && stack.length === 0;
}

function unsafeMarkup(content, format) {
  const decodeNumericEntities = (value) => value.replace(/&#(?:x([0-9a-f]+)|([0-9]+));?/gi, (_, hex, decimal) => {
    const point = Number.parseInt(hex || decimal, hex ? 16 : 10);
    return Number.isFinite(point) && point <= 0x10ffff ? String.fromCodePoint(point) : "";
  });
  const decodedContent = decodeNumericEntities(content);
  if (/<\s*\/?\s*(?:script|iframe|object|embed|form|base|link|meta|foreignObject)\b/i.test(content)) {
    return "active or nested document elements are not allowed";
  }
  if (/\son[a-z0-9_-]+\s*=/i.test(content) || /javascript\s*:/i.test(content)) {
    return "scripts and event handlers are not allowed";
  }
  // Reject secondary URL-bearing attributes outright. `srcset` has its own
  // comma-separated grammar and `poster` is fetched eagerly, so treating only
  // href/src as URLs would leave network-capable markup for CSP to catch.
  if (/\s(?:srcset|imagesrcset|poster|ping|action|formaction|background|longdesc)\s*=/i.test(content)) {
    return "secondary navigation and resource attributes are not allowed";
  }
  if (/@import\b/i.test(decodedContent) || /url\(\s*["']?\s*(?:https?:|\/\/|file:)/i.test(decodedContent)) {
    return "materials cannot load remote styles or files";
  }
  if (!hasOnlySafeCssUrls(decodedContent, format)) {
    return "materials cannot load remote styles or files";
  }
  if (format === "svg") {
    if (/<\s*\/?\s*[a-z_][\w.-]*:/i.test(content)) {
      return "standalone SVG cannot contain namespace-prefixed elements";
    }
    if (/<\s*\/?\s*(?:style|animate|animateMotion|animateTransform|set|handler)\b/i.test(content)) {
      return "standalone SVG cannot contain styles, animation, or handlers";
    }
    if (/\s(?:style|xml:base|srcset)\s*=/i.test(content) || /\\/.test(content)) {
      return "standalone SVG cannot contain CSS escapes, document bases, or source sets";
    }
    if (/<!|<\?/i.test(content)) return "standalone SVG cannot contain declarations or processing instructions";
  }
  const uriAttribute = /\b(?:href|src|xlink:href)\s*=\s*(["'])([\s\S]*?)\1/gi;
  for (const match of content.matchAll(uriAttribute)) {
    const value = decodeNumericEntities(match[2]).trim();
    if (value && !value.startsWith("#") && !/^data:image\/(?:png|jpeg|gif|webp);base64,/i.test(value)) {
      return "links and images must be local anchors or embedded data images";
    }
  }
  if (/\b(?:href|src|xlink:href)\s*=\s*[^"'\s>]/i.test(content)) {
    return "link and image values must be quoted";
  }
  if (format === "svg" && !validStandaloneSvg(content)) {
    return "SVG material must contain one complete <svg> element";
  }
  return null;
}

/** Parse and validate one material/strata fence. No generated markup is executed here. */
export function parseMaterial(source) {
  if (typeof source !== "string" || !source.trim()) return { ok: false, error: "Material JSON is empty." };
  if (utf8Bytes(source) > MAX_MATERIAL_BYTES) return { ok: false, error: "Material exceeds the 256 KiB limit." };
  let value;
  try {
    value = JSON.parse(source);
  } catch {
    return { ok: false, error: "Material must be one valid JSON object." };
  }
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return { ok: false, error: "Material must be one JSON object." };
  }
  if (value.version !== 1) return { ok: false, error: "Material version must be 1." };
  const title = cleanTitle(value.title);
  if (!title) return { ok: false, error: "Material title must be 1–80 printable characters." };
  const format = typeof value.format === "string" ? value.format.toLowerCase() : "";
  if (!FORMATS.has(format)) return { ok: false, error: "Material format must be html, svg, markdown, json, or text." };

  let content = value.content;
  if (format === "json" && typeof content !== "string") {
    try {
      content = JSON.stringify(content, null, 2);
    } catch {
      content = null;
    }
  }
  if (typeof content !== "string" || !content.trim()) return { ok: false, error: "Material content must not be empty." };
  if (utf8Bytes(content) > MAX_MATERIAL_BYTES) return { ok: false, error: "Material content exceeds the 256 KiB limit." };
  if (format === "json") {
    try {
      content = JSON.stringify(JSON.parse(content), null, 2);
    } catch {
      return { ok: false, error: "JSON material content must be valid JSON." };
    }
    if (utf8Bytes(content) > MAX_MATERIAL_BYTES) {
      return { ok: false, error: "Normalized JSON material content exceeds the 256 KiB limit." };
    }
  }
  if (format === "html" || format === "svg") {
    const unsafe = unsafeMarkup(content, format);
    if (unsafe) return { ok: false, error: `Unsafe material: ${unsafe}.` };
  }
  const height = value.height === undefined ? 420 : Number(value.height);
  if (!Number.isInteger(height) || height < 180 || height > 900) {
    return { ok: false, error: "Material height must be a whole number from 180 to 900." };
  }
  return {
    ok: true,
    material: {
      version: 1,
      title,
      format,
      content,
      height,
      filename: safeFilename(value.filename, title, format),
    },
  };
}

function escapeHtml(value) {
  return value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
}

function passiveContent(material) {
  if (material.format === "html") return material.content;
  if (material.format === "svg") return `<main class="svg-material">${material.content}</main>`;
  const label = material.format === "markdown" ? "Markdown" : material.format === "json" ? "Data" : "Text";
  return `<main><div class="passive-label">${label}</div><pre>${escapeHtml(material.content)}</pre></main>`;
}

/** A standalone opaque-origin iframe document with no scripts, network, forms, or parent access. */
export function materialPreviewDocument(material) {
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${CSP}"><meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escapeHtml(material.title)}</title><style>:root{color-scheme:dark light;font-family:Inter,ui-sans-serif,system-ui,sans-serif}*{box-sizing:border-box}html,body{min-height:100%;margin:0}body{padding:18px;background:#0b1020;color:#e7edf8}main{max-width:100%;margin:auto}pre{margin:0;white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.55 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}.passive-label{margin-bottom:10px;color:#8ca3c7;font-size:12px;text-transform:uppercase;letter-spacing:.08em}.svg-material{display:grid;place-items:center;min-height:100%}.svg-material>svg{max-width:100%;height:auto}a{color:#80bfff}button,input,select,textarea{font:inherit}@media(prefers-color-scheme:light){body{background:#f7f9fd;color:#152033}.passive-label{color:#52657f}}</style></head><body>${passiveContent(material)}</body></html>`;
}

/** The exact bytes Consilium saves after the human chooses an export path. */
export function materialDownload(material) {
  return {
    filename: material.filename,
    mime: MIME_TYPES[material.format],
    content: material.format === "html" ? materialPreviewDocument(material) : material.content,
  };
}
