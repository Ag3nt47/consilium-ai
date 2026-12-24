// What a page shown in the workspace is told about light and dark.
//
// The workspace's own frame (its header, tabs and buttons) follows Consilium's theme. What is
// shown inside it does not: a web page, an AI-made window or a document keeps its own colours.
// The one thing a host can properly offer a page is which of its own palettes to use, for a page
// that has both a light and a dark one. This is that choice. It never recolours a page.

export const PREVIEW_SCHEMES = ["native", "app", "light", "dark"];
export const PREVIEW_SCHEME_KEY = "consilium-workspace-preview-scheme";
export const PREVIEW_SCHEME_LABELS = { native: "Native", app: "App theme", light: "Light", dark: "Dark" };

export function readPreviewScheme(stored) {
  return PREVIEW_SCHEMES.includes(stored) ? stored : "native";
}

export function nextPreviewScheme(current) {
  return PREVIEW_SCHEMES[(PREVIEW_SCHEMES.indexOf(readPreviewScheme(current)) + 1) % PREVIEW_SCHEMES.length];
}

/**
 * The CSS `color-scheme` to put on the preview's frame. `native` offers both, so the page gets
 * what this computer prefers, as it would in a browser; `app` passes on whether Consilium's
 * theme is a light or a dark one.
 */
export function previewColorScheme(choice, appScheme) {
  const scheme = readPreviewScheme(choice);
  if (scheme === "native") return "light dark";
  if (scheme === "app") return String(appScheme).includes("light") && !String(appScheme).includes("dark") ? "light" : "dark";
  return scheme;
}
