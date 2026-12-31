// Checks every card in the video's script with the app's own checker (src/genui.mjs), so a card
// that would be shown as plain text is caught before anything is filmed.
import { parseWidget } from "../../src/genui.mjs";
import { allWidgets } from "./content.mjs";

let failed = 0;
for (const { scene, source } of allWidgets()) {
  const result = parseWidget(source);
  const { widget_id, type } = JSON.parse(source);
  if (!result.ok) { failed++; console.log(`FAIL ${scene}/${widget_id} (${type}): ${result.error}`); }
  else console.log(`ok   ${scene}/${widget_id} (${type}, ${Math.round(source.length / 1024)} kB)`);
}
process.exit(failed ? 1 : 0);
