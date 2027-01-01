// On request, send a still of a diagram or 3D model already drawn in Consilium.
// Both use image_canvas outside the live card translation. Only the PNG and its
// identifying labels leave this renderer.
import { cardStoryline } from "./card-scene.mjs";
import { parseScene } from "./scene.mjs";

const PNG = "data:image/png;base64,";
const MAX_BYTES = 2 * 1024 * 1024;
const MAX_SIDE = 4096;

function fits(image) {
  const length = image.length - PNG.length;
  const padding = image.endsWith("==") ? 2 : image.endsWith("=") ? 1 : 0;
  return length >= 32 && length % 4 === 0 && length / 4 * 3 - padding <= MAX_BYTES;
}

// The canvas supplies the PNG. Check its byte count and the dimensions in its IHDR
// before building a frame, including when a caller bypasses the render step.
function boundedPng(image) {
  if (typeof image !== "string" || !image.startsWith(PNG) || !fits(image)) return false;
  try {
    const header = atob(image.slice(PNG.length, PNG.length + 32));
    if (!header.startsWith("\x89PNG\r\n\x1a\n\0\0\0\rIHDR")) return false;
    const view = new DataView(Uint8Array.from(header, (c) => c.charCodeAt(0)).buffer);
    return [view.getUint32(16), view.getUint32(20)].every((side) => side > 0 && side <= MAX_SIDE);
  } catch {
    return false;
  }
}

export function snapshotScene(card, image) {
  const diagram = card?.type === "diagram" && card.data?.language === "mermaid";
  const model = card?.type === "model" && Array.isArray(card.data?.parts) && card.data.parts.length > 0;
  if ((!diagram && !model) || !["ready", "partial"].includes(card.state)) {
    return { ok: false, reason: "Choose a current, rendered diagram or model." };
  }
  if (!boundedPng(image)) return { ok: false, reason: "A snapshot needs a PNG up to 2 MiB and 4096 pixels per side." };
  const { id, version, title } = card;
  const scene = {
    type: "SCENE_SPAWN", storyline_id: cardStoryline(id), ttl_seconds: null,
    briefing: { voice: "off" },
    windows: [{
      id, version, title, component: "image_canvas", severity: "info",
      payload: { alt: title, image, caption: `${model ? "Model" : "Diagram"} snapshot · v${version}` },
    }],
  };
  const checked = parseScene(JSON.stringify(scene));
  return checked.ok ? { ok: true, scene } : { ok: false, reason: checked.error };
}

// Reuse only a self-contained SVG. Local marker references like url(#arrow) are common.
// The clone is decoded in image mode, never inserted into a live document.
function selfContained(svg) {
  if (svg.querySelector("script, foreignObject, image, feImage, iframe, object, embed, animate, set")) return false;
  const external = /@import|url\s*\((?!\s*['"]?#)/i;
  for (const node of [svg, ...svg.querySelectorAll("*")]) {
    if (node.localName === "style" && external.test(node.textContent)) return false;
    for (const { localName, value } of node.attributes) {
      if (/^on/i.test(localName) || (localName === "href" && !value.startsWith("#")) || external.test(value)) return false;
    }
  }
  return true;
}

export async function diagramPng(svg) {
  const { width, height } = svg.viewBox.baseVal;
  if (![width, height].every((side) => Number.isFinite(side) && side > 0)) throw new Error("The diagram has no usable drawing area.");
  if (!selfContained(svg)) throw new Error("Only self-contained SVG diagrams can be sent as snapshots.");
  // Preserve aspect ratio. A 2x render keeps small labels legible. Bound the bitmap
  // before decoding, even if the source asks for a very large drawing area.
  const [pixelsWide, pixelsHigh] = dimensions(width, height, 2);
  const copy = svg.cloneNode(true);
  copy.removeAttribute("style");
  copy.setAttribute("width", String(pixelsWide));
  copy.setAttribute("height", String(pixelsHigh));
  const image = new Image();
  image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(copy));
  await image.decode();
  return picture(image, pixelsWide, pixelsHigh, "#171b26");
}

function dimensions(width, height, maxScale) {
  const scale = Math.min(maxScale, MAX_SIDE / Math.max(width, height), Math.sqrt(4_000_000 / (width * height)));
  return [Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))];
}

// Called immediately after rendering, before WebGL releases its drawing buffer.
// Copy just this canvas and fill transparent areas with the model card's paper.
export function modelPng(frame, background) {
  if (![frame.width, frame.height].every((side) => Number.isFinite(side) && side > 0)) {
    throw new Error("The model has no usable drawing area.");
  }
  const [width, height] = dimensions(frame.width, frame.height, 1);
  return picture(frame, width, height, background);
}

function picture(image, pixelsWide, pixelsHigh, background) {
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("A canvas is unavailable for this snapshot.");
  for (const factor of [1, 0.7, 0.5, 0.33]) {
    canvas.width = Math.max(1, Math.round(pixelsWide * factor));
    canvas.height = Math.max(1, Math.round(pixelsHigh * factor));
    ctx.fillStyle = background;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
    const png = canvas.toDataURL("image/png");
    if (boundedPng(png)) return png;
  }
  throw new Error("The snapshot is too large for Aurelia. Try a smaller view.");
}
