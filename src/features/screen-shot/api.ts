import { command } from "../backend";

export interface Taken { pictures: string[]; with: string; note: string }

// Drawn for the browser demo, which cannot see the screen and says so.
const drawn = `<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="800"><rect width="1280" height="800" fill="#22405a"/><rect x="120" y="90" width="820" height="560" rx="10" fill="#f4f1ea"/><rect x="120" y="90" width="820" height="44" rx="10" fill="#d8d3c6"/><g font-family="sans-serif" fill="#33302a"><text x="150" y="120" font-size="19">Ridgeline: account</text><text x="160" y="200" font-size="30">Trail settings</text><text x="160" y="260" font-size="20">Name: Ada Example</text><text x="160" y="300" font-size="20">Card: 0000 0000 0000 0000</text><text x="160" y="380" font-size="20" fill="#b3261e">The map could not be loaded.</text></g><rect x="700" y="470" width="450" height="240" rx="10" fill="#141a22"/><text x="730" y="520" font-family="monospace" font-size="18" fill="#9fe3b0">$ npm run dev</text></svg>`;

export const takePicture = command<{ hide: boolean }, Taken>("screen_shot_take", () => ({
  pictures: [`data:image/svg+xml,${encodeURIComponent(drawn)}`], with: "the demo", note: "This is a drawing: the browser demo cannot see your screen.",
}));
