#!/usr/bin/env node

import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const DEFAULT_FILE = new URL("../docs/local-skills/kit-web-resources.md", import.meta.url);
const URL_PATTERN = /https?:\/\/[^\s`|<>"']+/g;
const DEFAULT_TIMEOUT_MS = 20_000;
const MAX_CONCURRENCY = 4;

function usage() {
  return "Usage: node scripts/check-skill-links.mjs [--file path] [--live] [--timeout-ms milliseconds]";
}

function parseArgs(args) {
  const options = { file: DEFAULT_FILE, live: false, timeoutMs: DEFAULT_TIMEOUT_MS };
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--live") {
      options.live = true;
    } else if (arg === "--file" && args[i + 1]) {
      options.file = new URL(args[++i], new URL("file://" + process.cwd() + "/"));
    } else if (arg === "--timeout-ms" && Number.isFinite(Number(args[i + 1])) && Number(args[i + 1]) > 0) {
      options.timeoutMs = Number(args[++i]);
    } else {
      throw new Error(`${usage()}\nUnknown or incomplete option: ${arg}`);
    }
  }
  return options;
}

function trimUrl(raw) {
  let value = raw;
  value = value.replace(/\)\.[A-Za-z_$][\w$]*$/, ")");
  while (/[.,;:!?"']$/.test(value)) value = value.slice(0, -1);
  while (value.endsWith(")") && !value.includes("(")) value = value.slice(0, -1);
  return value;
}

function extractLinks(markdown) {
  const links = [];
  const lines = markdown.split(/\r?\n/);
  for (let line = 0; line < lines.length; line += 1) {
    for (const match of lines[line].matchAll(URL_PATTERN)) {
      links.push({ line: line + 1, url: trimUrl(match[0]) });
    }
  }
  return links;
}

function validateUrl(entry) {
  let parsed;
  try {
    parsed = new URL(entry.url);
  } catch {
    throw new Error(`line ${entry.line}: invalid URL ${entry.url}`);
  }
  if (parsed.protocol !== "https:") throw new Error(`line ${entry.line}: URL is not HTTPS: ${entry.url}`);
  if (parsed.username || parsed.password) throw new Error(`line ${entry.line}: URL contains credentials: ${entry.url}`);
  if (!parsed.hostname) throw new Error(`line ${entry.line}: URL has no host: ${entry.url}`);
  return parsed;
}

function isTemplateUrl(url) {
  return /(?:^|[/.])(?:COMMAND|NAME|OWNER|REPO|BRANCH|PATH)(?:[/?.]|$)/i.test(url);
}

async function request(url, timeoutMs, fetchImpl = fetch) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    let response = await fetchImpl(url, { method: "HEAD", redirect: "follow", signal: controller.signal });
    if (response.status >= 400) {
      response = await fetchImpl(url, {
        method: "GET",
        headers: { Range: "bytes=0-0" },
        redirect: "follow",
        signal: controller.signal,
      });
    }
    response.body?.cancel();
    return response;
  } finally {
    clearTimeout(timer);
  }
}

async function checkLive(links, timeoutMs, fetchImpl = fetch) {
  const results = [];
  let next = 0;
  async function worker() {
    while (true) {
      const index = next++;
      if (index >= links.length) return;
      const entry = links[index];
      if (isTemplateUrl(entry.url)) {
        results[index] = { entry, skipped: true };
        continue;
      }
      try {
        const response = await request(entry.url, timeoutMs, fetchImpl);
        results[index] = { entry, status: response.status, ok: response.ok };
      } catch (error) {
        results[index] = { entry, error: error instanceof Error ? error.message : String(error) };
      }
    }
  }
  await Promise.all(Array.from({ length: Math.min(MAX_CONCURRENCY, links.length) }, worker));
  return results;
}

export { checkLive, extractLinks, isTemplateUrl, parseArgs, validateUrl };

async function main() {
  const options = parseArgs(process.argv.slice(2));
  const markdown = await readFile(options.file, "utf8");
  const links = extractLinks(markdown);
  if (!links.length) throw new Error(`No HTTPS links found in ${fileURLToPath(options.file)}`);
  for (const entry of links) validateUrl(entry);

  const unique = new Map(links.map((entry) => [entry.url, entry]));
  const templates = [...unique.values()].filter((entry) => isTemplateUrl(entry.url));
  const candidates = [...unique.values()].filter((entry) => !isTemplateUrl(entry.url));
  if (options.live) {
    const results = await checkLive(candidates, options.timeoutMs);
    const failures = results.filter((result) => result.error || !result.ok);
    if (failures.length) {
      const detail = failures.map(({ entry, status, error }) => `line ${entry.line}: ${entry.url} (${error ?? status})`).join("\n");
      throw new Error(`Unreachable or unsuccessful skill links:\n${detail}`);
    }
    console.log(`Validated ${unique.size} HTTPS links live (${templates.length} template links skipped).`);
  } else {
    console.log(`Validated ${unique.size} HTTPS links statically (${templates.length} template links; use --live to fetch ${candidates.length}).`);
  }
}

if (import.meta.url === new URL(`file://${process.argv[1]}`).href) {
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
