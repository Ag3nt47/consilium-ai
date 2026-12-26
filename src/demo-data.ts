// The demo's sample data and scripts, read only for a page that shows them: a browser, or the app
// while it plays its demo (demo-guard.mjs). main.tsx asks for it before the window is built.
let data: typeof import("./demo") | null = null;

export async function loadDemo() {
  data = await import("./demo");
}

export const demoData = () => data;
