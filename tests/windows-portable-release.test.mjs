import assert from "node:assert/strict";
import test from "node:test";
import { selectInstaller } from "../scripts/windows-portable-release.mjs";

const digest = "8221c6743afb87bfc4bdba5a326f1ea460328ba1c814c85cfea815983481d364";
const url = "https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.28/Consilium-Windows-Setup.exe";
const installer = {
  id: 990321113, state: "uploaded", size: 26837269, name: "Consilium-Windows-Setup.exe",
  digest: "sha256:" + digest, browser_download_url: url,
};
const release = {
  id: 507711121, tag_name: "v0.6.28", target_commitish: "2920641fd182a90c4b2633b79651517950455353",
  draft: false, prerelease: false, html_url: "https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.28",
  assets: [{ ...installer, name: "Consilium_0.6.28_x64-setup.exe" }, installer],
};

test("public timing selects only the fixed Windows alias from the pinned release", () => {
  assert.deepEqual(selectInstaller(release), {
    version: "0.6.28", commit: release.target_commitish, digest, url, size: 26837269,
  });
});

test("a new release, different source, draft or ambiguous setup cannot select a download", () => {
  for (const change of [
    { tag_name: "v0.6.29" }, { id: 1 }, { target_commitish: "main" }, { draft: true },
    { prerelease: true }, { html_url: release.html_url + "/other" }, { assets: null },
    { assets: [] }, { assets: [installer, installer] },
  ]) {
    assert.throws(() => selectInstaller({ ...release, ...change }), /reviewed/);
  }
  for (const change of [
    { id: 1 }, { state: "new" }, { size: 1 }, { digest: "sha256:" + "0".repeat(64) },
    { browser_download_url: url + "?alternate" }, { browser_download_url: url.replace("0.6.28", "0.6.27") },
    { browser_download_url: url.replace("Ag3nt47", "other") },
  ]) {
    assert.throws(() => selectInstaller({ ...release, assets: [{ ...installer, ...change }] }), /reviewed/);
  }
});
