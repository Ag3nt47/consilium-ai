import { extname } from "node:path";
import { parseSource, readSource, sourceParser, supportedSourceExtensions } from "./parse-source.mjs";
import { outlineSource } from "./source-outline.mjs";
import { outlineText, textLanguage } from "./text-outline.mjs";

try {
  const [file, scopeArg, filter, ...extra] = process.argv.slice(2);
  const filterOnly = scopeArg === "--filter";
  if (!file || extra.length || (filterOnly && !filter?.trim()) || !(textLanguage(file) || supportedSourceExtensions.has(extname(file).toLowerCase()))) {
    throw new Error("Usage: node scripts/symbol-map.mjs <source file> [top-level function | --filter] [symbol filter]");
  }
  const functionName = filterOnly ? undefined : scopeArg;
  const { rows, omitted } = textLanguage(file) ? outlineText(file, readSource(file), functionName, filter) : outlineSource(sourceParser(), parseSource(file), functionName, filter);
  console.log(`${JSON.stringify(file)} — ${rows.length} rows`);
  for (const row of rows) console.log(row);
  if (omitted) console.log(`${omitted} additional rows omitted.`);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
