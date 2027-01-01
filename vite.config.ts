import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";

// Tauri serves the built files itself; the dev server is only used by `tauri dev`.
const { version } = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8")) as { version: string };

export default defineConfig({
  // The app's own version, shown next to the Consilium name in the sidebar.
  define: { __APP_VERSION__: JSON.stringify(version) },
  plugins: [
    react(),
    {
      name: "consilium-local-progress",
      enforce: "pre",
      // The desktop progress widget needs the ledger text, not the maintainers' issue URLs.
      load(id) {
        if (!id.replaceAll("\\", "/").endsWith("/docs/UPGRADE_STATUS.md?raw")) return;
        const text = readFileSync(new URL("./docs/UPGRADE_STATUS.md", import.meta.url), "utf8")
          .replace(/\[([^\]\n]+)\]\(https:\/\/github\.com\/[^)\n]+\)/g, "$1")
          .replace(/https:\/\/github\.com\/[^\s)\]]+/g, "project reference");
        return "export default " + JSON.stringify(text);
      },
    },
    {
      name: "consilium-typescript-notices",
      apply: "build",
      generateBundle() {
        for (const file of ["LICENSE.txt", "ThirdPartyNoticeText.txt"]) {
          this.emitFile({
            type: "asset",
            fileName: `licenses/TypeScript-${file}`,
            source: readFileSync(new URL(`./node_modules/typescript-ast/${file}`, import.meta.url)),
          });
        }
      },
    },
  ],
  worker: { format: "es" }, // Keep the local parser and declarations in separately loaded chunks.
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    target: "es2021",
    outDir: "dist",
    sourcemap: false,
  },
});
