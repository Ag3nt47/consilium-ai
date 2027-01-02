// Public runner measurement only. Never select a repository for the installed app.
import { pathToFileURL } from "node:url";

const repo = "Ag3nt47/consilium-ai";
const version = "0.6.28";
const commit = "2920641fd182a90c4b2633b79651517950455353";
const digest = "8221c6743afb87bfc4bdba5a326f1ea460328ba1c814c85cfea815983481d364";
const name = "Consilium-Windows-Setup.exe";
const releases = "https://github.com/" + repo + "/releases";

export function selectInstaller(release) {
  if (release?.id !== 507711121 || release.draft !== false || release.prerelease !== false ||
      release.tag_name !== "v" + version || release.target_commitish !== commit ||
      release.html_url !== releases + "/tag/v" + version || !Array.isArray(release.assets)) {
    throw new Error("The latest public release no longer matches the reviewed Windows trial.");
  }
  const matches = release.assets.filter(asset => asset?.name === name);
  const asset = matches[0];
  if (matches.length !== 1 || asset.id !== 990321113 || asset.state !== "uploaded" ||
      asset.size !== 26837269 || asset.digest !== "sha256:" + digest ||
      asset.browser_download_url !== releases + "/download/v" + version + "/" + name) {
    throw new Error("Expected exactly one reviewed Windows setup asset.");
  }
  return { version, commit, digest, url: asset.browser_download_url, size: asset.size };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const env = process.env;
  if (process.platform !== "win32" || env.RUNNER_ENVIRONMENT !== "github-hosted" ||
      env.GITHUB_ACTIONS !== "true" || env.GITHUB_REPOSITORY !== repo) {
    throw new Error("Use the hosted Windows portable update workflow.");
  }
  const started = performance.now();
  const response = await fetch("https://api.github.com/repos/" + repo + "/releases/latest", {
    headers: { Accept: "application/vnd.github+json", "User-Agent": "Consilium-portable-update-trial" },
    credentials: "omit", redirect: "error", signal: AbortSignal.timeout(15000),
  });
  if (!response.ok) throw new Error("Public release lookup returned HTTP " + response.status);
  const installer = selectInstaller(await response.json());
  console.log(JSON.stringify({ ...installer, lookupMs: Math.round(performance.now() - started) }));
}
