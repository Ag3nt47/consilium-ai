export const MATERIAL_LANGUAGES = new Set(["material", "strata"]);
export const MAX_MATERIAL_BYTES = 256 * 1024;

const FORMATS = new Set(["html", "svg", "markdown", "json", "text", "link"]);
const EXTENSIONS = { html: "html", svg: "svg", markdown: "md", json: "json", text: "txt", link: "txt" };
const MIME_TYPES = {
  html: "text/html;charset=utf-8",
  svg: "image/svg+xml;charset=utf-8",
  markdown: "text/markdown;charset=utf-8",
  json: "application/json;charset=utf-8",
  text: "text/plain;charset=utf-8",
  link: "text/plain;charset=utf-8",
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

function jsonStringUtf8Bytes(value, limit) {
  let bytes = 2; // Opening and closing quotes.
  for (let index = 0; index < value.length; index += 1) {
    const point = value.charCodeAt(index);
    if (point === 0x22 || point === 0x5c) {
      bytes += 2;
    } else if (point <= 0x1f) {
      bytes += point === 0x08 || point === 0x09 || point === 0x0a || point === 0x0c || point === 0x0d ? 2 : 6;
    } else if (point >= 0xd800 && point <= 0xdbff) {
      const next = value.charCodeAt(index + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4;
        index += 1;
      } else {
        bytes += 6;
      }
    } else if (point >= 0xdc00 && point <= 0xdfff) {
      bytes += 6;
    } else if (point <= 0x7f) {
      bytes += 1;
    } else if (point <= 0x7ff) {
      bytes += 2;
    } else {
      bytes += 3;
    }
    if (bytes > limit) return bytes;
  }
  return bytes;
}

/** Exact byte count for JSON.stringify(value, null, 2), capped before allocation. */
function prettyJsonUtf8Bytes(value, limit) {
  let bytes = 0;
  const pending = [{ value, depth: 0 }];
  const add = (amount) => {
    bytes += amount;
    return bytes <= limit;
  };

  while (pending.length > 0 && bytes <= limit) {
    const current = pending.pop();
    const item = current.value;
    if (item === null) {
      add(4);
    } else if (typeof item === "string") {
      add(jsonStringUtf8Bytes(item, limit - bytes));
    } else if (typeof item === "number") {
      add(JSON.stringify(item).length);
    } else if (typeof item === "boolean") {
      add(item ? 4 : 5);
    } else if (Array.isArray(item)) {
      if (item.length === 0) {
        add(2);
        continue;
      }
      const indentation = 2 * (current.depth + 1);
      const fixed = 3 + item.length * indentation + (item.length - 1) +
        item.length + 2 * current.depth;
      if (!add(fixed)) continue;
      for (let index = item.length - 1; index >= 0; index -= 1) {
        pending.push({ value: item[index], depth: current.depth + 1 });
      }
    } else if (typeof item === "object") {
      const keys = Object.keys(item);
      if (keys.length === 0) {
        add(2);
        continue;
      }
      const indentation = 2 * (current.depth + 1);
      const fixed = 3 + keys.length * indentation + keys.length * 2 +
        (keys.length - 1) + keys.length + 2 * current.depth;
      if (!add(fixed)) continue;
      for (let index = keys.length - 1; index >= 0; index -= 1) {
        const key = keys[index];
        if (!add(jsonStringUtf8Bytes(key, limit - bytes))) break;
        pending.push({ value: item[key], depth: current.depth + 1 });
      }
    } else {
      return null;
    }
  }
  return bytes;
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
  if (!FORMATS.has(format)) return { ok: false, error: "Material format must be html, svg, markdown, json, text, or link." };

  let content = value.content;
  if (format === "json") {
    let jsonValue = content;
    if (typeof content === "string") {
      if (!content.trim()) return { ok: false, error: "Material content must not be empty." };
      if (utf8Bytes(content) > MAX_MATERIAL_BYTES) return { ok: false, error: "Material content exceeds the 256 KiB limit." };
      try {
        jsonValue = JSON.parse(content);
      } catch {
        return { ok: false, error: "JSON material content must be valid JSON." };
      }
    }
    const normalizedBytes = prettyJsonUtf8Bytes(jsonValue, MAX_MATERIAL_BYTES);
    if (normalizedBytes === null) return { ok: false, error: "Material content must not be empty." };
    if (normalizedBytes > MAX_MATERIAL_BYTES) {
      return { ok: false, error: "Normalized JSON material content exceeds the 256 KiB limit." };
    }
    try {
      content = JSON.stringify(jsonValue, null, 2);
    } catch {
      return { ok: false, error: "JSON material content must be valid JSON." };
    }
  } else {
    if (typeof content !== "string" || !content.trim()) return { ok: false, error: "Material content must not be empty." };
    if (utf8Bytes(content) > MAX_MATERIAL_BYTES) return { ok: false, error: "Material content exceeds the 256 KiB limit." };
  }
  if (format === "link") {
    try {
      const url = new URL(content.trim());
      if (url.protocol !== "https:" || url.username || url.password || url.href.length > 2048 || !isPublicWebHost(url.hostname)) {
        throw new Error("unsafe link");
      }
      content = url.href;
    } catch {
      return { ok: false, error: "Link material content must be one public HTTPS URL without embedded credentials." };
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

function isPublicWebHost(hostname) {
  const host = hostname.toLowerCase().replace(/\.$/, "");
  if (!host || host === "localhost" || host.endsWith(".localhost") || host.endsWith(".local") || host.endsWith(".internal")) return false;
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(host) || host.includes(":")) return false;
  return true;
}

function markdownInline(value) {
  return escapeHtml(value)
    .replace(/`([^`\n]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>")
    .replace(/__([^_\n]+)__/g, "<strong>$1</strong>")
    .replace(/~~([^~\n]+)~~/g, "<del>$1</del>")
    .replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>")
    .replace(/(^|[^_])_([^_\n]+)_/g, "$1<em>$2</em>");
}

function markdownCells(line) {
  return line.trim().replace(/^\||\|$/g, "").split("|").map((cell) => cell.trim());
}

function isMarkdownTableDivider(line) {
  const cells = markdownCells(line);
  return cells.length > 0 && cells.every((cell) => /^:?-{3,}:?$/.test(cell));
}

/** Render a deliberately small Markdown subset after escaping every source token. */
function markdownContent(source) {
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  const output = ['<main class="markdown-document">'];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (!line.trim()) {
      index += 1;
      continue;
    }

    const fence = line.match(/^\s{0,3}```([a-z0-9_-]*)\s*$/i);
    if (fence) {
      const code = [];
      index += 1;
      while (index < lines.length && !/^\s{0,3}```\s*$/.test(lines[index])) {
        code.push(lines[index]);
        index += 1;
      }
      if (index < lines.length) index += 1;
      const language = fence[1] ? ` data-language="${escapeHtml(fence[1])}"` : "";
      output.push(`<pre class="markdown-code"><code${language}>${escapeHtml(code.join("\n"))}</code></pre>`);
      continue;
    }

    const heading = line.match(/^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$/);
    if (heading) {
      const level = heading[1].length;
      output.push(`<h${level}>${markdownInline(heading[2])}</h${level}>`);
      index += 1;
      continue;
    }

    if (/^\s{0,3}(?:-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
      output.push("<hr>");
      index += 1;
      continue;
    }

    if (index + 1 < lines.length && line.includes("|") && isMarkdownTableDivider(lines[index + 1])) {
      const headers = markdownCells(line);
      index += 2;
      const rows = [];
      while (index < lines.length && lines[index].includes("|") && lines[index].trim()) {
        rows.push(markdownCells(lines[index]));
        index += 1;
      }
      output.push("<div class=\"markdown-table-wrap\"><table><thead><tr>");
      for (const header of headers) output.push(`<th>${markdownInline(header)}</th>`);
      output.push("</tr></thead><tbody>");
      for (const row of rows) {
        output.push("<tr>");
        for (let cell = 0; cell < headers.length; cell += 1) {
          output.push(`<td>${markdownInline(row[cell] ?? "")}</td>`);
        }
        output.push("</tr>");
      }
      output.push("</tbody></table></div>");
      continue;
    }

    if (/^\s{0,3}>\s?/.test(line)) {
      const quote = [];
      while (index < lines.length && /^\s{0,3}>\s?/.test(lines[index])) {
        quote.push(lines[index].replace(/^\s{0,3}>\s?/, ""));
        index += 1;
      }
      output.push(`<blockquote>${quote.map(markdownInline).join("<br>")}</blockquote>`);
      continue;
    }

    const list = line.match(/^\s{0,3}([-+*]|\d+[.)])\s+(.+)$/);
    if (list) {
      const ordered = /^\d/.test(list[1]);
      const tag = ordered ? "ol" : "ul";
      output.push(`<${tag}>`);
      while (index < lines.length) {
        const item = lines[index].match(/^\s{0,3}([-+*]|\d+[.)])\s+(.+)$/);
        if (!item || /^\d/.test(item[1]) !== ordered) break;
        output.push(`<li>${markdownInline(item[2])}</li>`);
        index += 1;
      }
      output.push(`</${tag}>`);
      continue;
    }

    const paragraph = [line.trim()];
    index += 1;
    while (index < lines.length && lines[index].trim() &&
      !/^\s{0,3}(?:#{1,6}\s+|```|>\s?|[-+*]\s+|\d+[.)]\s+)/.test(lines[index]) &&
      !(index + 1 < lines.length && lines[index].includes("|") && isMarkdownTableDivider(lines[index + 1]))) {
      paragraph.push(lines[index].trim());
      index += 1;
    }
    output.push(`<p>${markdownInline(paragraph.join(" "))}</p>`);
  }
  output.push("</main>");
  return output.join("");
}

function passiveContent(material) {
  if (material.format === "html") return material.content;
  if (material.format === "svg") return `<main class="svg-material">${material.content}</main>`;
  if (material.format === "markdown") return markdownContent(material.content);
  const label = material.format === "json" ? "Data" : material.format === "link" ? "Website" : "Text";
  return `<main><div class="passive-label">${label}</div><pre>${escapeHtml(material.content)}</pre></main>`;
}

/** A standalone opaque-origin iframe document with no scripts, network, forms, or parent access. */
export function materialPreviewDocument(material) {
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${CSP}"><meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${escapeHtml(material.title)}</title><style>:root{color-scheme:dark light;font-family:Inter,ui-sans-serif,system-ui,sans-serif}*{box-sizing:border-box}html,body{min-height:100%;margin:0}body{padding:18px;background:#0b1020;color:#e7edf8}main{max-width:100%;margin:auto}pre{margin:0;white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.55 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}.passive-label{margin-bottom:10px;color:#8ca3c7;font-size:12px;text-transform:uppercase;letter-spacing:.08em}.svg-material{display:grid;place-items:center;min-height:100%}.svg-material>svg{max-width:100%;height:auto}.markdown-document{line-height:1.6}.markdown-document :first-child{margin-top:0}.markdown-document h1,.markdown-document h2,.markdown-document h3{line-height:1.2;margin:1.25em 0 .55em}.markdown-document h1{font-size:1.85rem}.markdown-document h2{font-size:1.45rem}.markdown-document h3{font-size:1.2rem}.markdown-document p,.markdown-document ul,.markdown-document ol,.markdown-document blockquote{margin:.7em 0}.markdown-document blockquote{border-left:3px solid #6786b8;margin-left:0;padding:.2em 0 .2em 1em;color:#b9c8df}.markdown-document code{border-radius:4px;background:#1a2438;padding:.12em .35em;font:12px/1.5 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}.markdown-document .markdown-code{border:1px solid #26344e;border-radius:8px;background:#111a2b;padding:12px;overflow:auto}.markdown-document .markdown-code code{background:none;padding:0}.markdown-table-wrap{max-width:100%;overflow:auto}.markdown-document table{width:100%;border-collapse:collapse;margin:.8em 0}.markdown-document th,.markdown-document td{border:1px solid #33435f;padding:.45em .6em;text-align:left}.markdown-document th{background:#172239}.markdown-document hr{border:0;border-top:1px solid #33435f;margin:1.3em 0}a{color:#80bfff}button,input,select,textarea{font:inherit}@media(prefers-color-scheme:light){body{background:#f7f9fd;color:#152033}.passive-label{color:#52657f}.markdown-document blockquote{color:#52657f}.markdown-document code{background:#e9eef6}.markdown-document .markdown-code{background:#f0f3f8;border-color:#c8d2e1}.markdown-document th{background:#edf2f8}.markdown-document th,.markdown-document td{border-color:#c8d2e1}}</style></head><body>${passiveContent(material)}</body></html>`;
}

/** The exact bytes Consilium saves after the human chooses an export path. */
export function materialDownload(material) {
  return {
    filename: material.filename,
    mime: MIME_TYPES[material.format],
    content: material.format === "html" ? materialPreviewDocument(material) : material.content,
  };
}
