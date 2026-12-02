import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const script = await readFile(new URL("../scripts/windows-preview-instance-smoke.ps1", import.meta.url), "utf8");
const audioHarness = await readFile(new URL("../scripts/windows-preview-audio-smoke.mjs", import.meta.url), "utf8");

test("Windows preview acceptance pins the real Consilium main window", () => {
  assert.match(script, /EnumWindows\(/);
  assert.match(script, /\.Title -ceq 'Consilium'/);
  assert.match(script, /-not \$_\.ToolWindow/);
  assert.match(script, /\.ClientWidth -gt 0 -and \$_\.ClientHeight -gt 0/);
  assert.match(script, /Pinned real Consilium main window/);
  assert.doesNotMatch(script, /\.MainWindowHandle\b/);
});

test("Windows preview acceptance closes only a pinned verified HWND", () => {
  assert.match(script, /\$mainWindows\.TryGetValue\(\$Process\.Id/);
  assert.match(script, /IsOwnedBy\(\$window, \[uint32\]\$Process\.Id\)/);
  assert.match(script, /IsRealMain\(\$window, \[uint32\]\$Primary\.Id\)/);
  assert.match(script, /PostMessageW\(window, WM_CLOSE/);
  assert.doesNotMatch(script, /\.CloseMainWindow\(/);
});

test("Windows preview failure diagnostics identify every candidate HWND", () => {
  for (const field of ["title=", "class=", "style=", "exStyle=", "toolWindow=", "client="]) {
    assert.ok(script.includes(field), `missing ${field} from window diagnostics`);
  }
});
test("Windows audio acceptance discovers an isolated ephemeral WebView2 port", () => {
  assert.match(script, /--remote-debugging-port=0/);
  assert.match(script, /EBWebView\/DevToolsActivePort/);
  assert.match(script, /Get-WebViewDebugPort \$webViewData \$audioApp/);
  assert.doesNotMatch(script, /\$port = 47923/);
});

test("Windows audio acceptance scopes elevated WebView2 overrides to Consilium", () => {
  assert.match(script, /HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2/);
  assert.match(script, /\$application = 'consilium\.exe'/);
  assert.match(script, /AdditionalBrowserArguments = \$browserArguments/);
  assert.match(script, /UserDataFolder = \$webViewData/);
  assert.match(script, /Remove-ItemProperty -LiteralPath \$path -Name \$application/);
});

test("Windows audio acceptance waits for Tauri IPC before invoking commands", () => {
  assert.match(audioHarness, /async function waitForTauriRuntime\(\)/);
  assert.match(audioHarness, /typeof globalThis\.__TAURI_INTERNALS__\?\.invoke === "function"/);
  assert.match(audioHarness, /await waitForTauriRuntime\(\)/);
});
