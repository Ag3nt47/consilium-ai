import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

const script = await readFile(new URL("../scripts/windows-preview-instance-smoke.ps1", import.meta.url), "utf8");
const workflow = await readFile(new URL("../.github/workflows/windows-preview-acceptance.yml", import.meta.url), "utf8");
const audio = await readFile(new URL("../scripts/windows-preview-audio-smoke.mjs", import.meta.url), "utf8");
const sessions = await readFile(new URL("../scripts/windows-audio-session-tracker.cs", import.meta.url), "utf8");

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

test("Windows audio acceptance preserves exact binary receipts", () => {
  assert.match(script, /Write-AudioBinaryReceipt/);
  assert.match(script, /Consilium-Windows-Setup\.exe/);
  assert.match(script, /Get-FileHash -Algorithm SHA256/);
  assert.match(script, /'consilium\.exe'/);
  assert.match(script, /receipt\.json/);
  assert.match(script, /audio-results\.json/);
  assert.match(script, /Complete-AudioBinaryReceipt/);
  assert.match(script, /exit_code = \$exitCode/);
  assert.match(script, /closed_normally = \$ClosedNormally/);
  assert.match(script, /Get-AudioProcessTree/);
  assert.match(script, /webview_process_ids/);
  assert.match(script, /Audio capture target PID/);
  assert.match(script, /audio-test app closed normally with exit code/);
  assert.match(workflow, /Consilium-windows-audio-receipt/);
  assert.match(workflow, /actions\/upload-artifact@v7/);
  assert.match(workflow, /if: always\(\) && inputs\.native_audio/);
});

test("Windows audio acceptance covers blob-backed media playback", () => {
  assert.match(audio, /new Audio\(url\)/);
  assert.match(audio, /HTMLAudioElement and WASAPI playback/);
  assert.match(audio, /playedSeconds >= 0\.5/);
  assert.match(audio, /activeBandFrames >= 2/);
});

test("Windows audio acceptance requires fresh sustained silence after playback", () => {
  assert.match(audio, /postEndStart = frames\.length/);
  assert.match(audio, /postEndLastAt - postEndFirstAt/);
  assert.match(audio, /postEndElapsedMs: after\.length \? postEndLastAt - endedAt : 0/);
  assert.match(audio, /postEndFrames >= 4 && result\.postEndSpanMs >= 500/);
  assert.match(audio, /postEndFrames >= 4 && readAloud\.postEndSpanMs >= 500/);
  assert.match(audio, /postEndPeak < 0\.002/);
});

test("Windows audio acceptance preserves measurements when assertions fail", () => {
  assert.match(audio, /const record = evidence\.checks\[name\] = \{ passed: false \}/);
  assert.match(audio, /const saveResult = \(result\) => \{ record\.result = result; \}/);
  assert.match(audio, /saveResult\(readAloud\)/);
  assert.match(audio, /saveResult\(result\)/);
  assert.match(script, /if \(-not \$check -or -not \$check\.result\) \{ continue \}/);
});

test("Windows voice acceptance waits for the new chat and live worklet before speech", () => {
  assert.match(audio, /runtime\.invoke\("list_conversations"\)/);
  assert.match(audio, /document\.querySelectorAll\("\.messages \.note\.note-system"\)/);
  assert.match(audio, /matchingSentinels\.length > previousMatchingSentinels/);
  assert.match(audio, /previousSystemSentinel\.isConnected/);
  assert.match(audio, /document\.querySelector\("\.conv\.active"\)/);
  assert.ok(
    audio.indexOf('document.querySelectorAll(".messages .note.note-system")') < audio.indexOf("newChat.click()"),
    "the old conversation sentinel must render before creating the new conversation",
  );
  assert.match(audio, /runtime\.invoke\("load_conversation", \{ id: createdConversationId \}\)/);
  assert.match(audio, /text\.startsWith\("Voice chat is on"\)/);
  assert.match(audio, /voiceConversationId !== createdConversationId/);
  assert.match(audio, /args\[1\] === "consilium-pcm-capture"/);
  assert.match(audio, /workletChunks >= 2/);
  assert.match(audio, /captureClockAdvancedMs < 250/);
  assert.match(audio, /posted \|\|=/);
  assert.match(audio, /while \(!fixture\.ended && Date\.now\(\) < playbackDeadline\)/);
  assert.doesNotMatch(audio, /while \(!fixture\.ended && !posted/);
  assert.match(audio, /fixtureEndedAtUnixMs \+ 120_000/);
  assert.match(audio, /evaluate\(testVoiceChat, \[\], 240_000\)/);
  assert.doesNotMatch(audio, /player\.start\(context\.currentTime \+ 1\.5\)/);
  assert.doesNotMatch(audio, /runtime\.invoke\s*=/);
});

test("Windows audio acceptance identifies the active rendering-session PIDs", () => {
  assert.match(sessions, /IConsiliumAudioSessionManager2/);
  assert.match(sessions, /GetProcessId\(out uint processId\)/);
  assert.match(sessions, /GetPeakValue\(out peak\)/);
  assert.match(script, /Get-AudioRouteSessions/);
  assert.match(script, /active_audio_session_process_ids/);
  assert.match(script, /Measured active Windows audio-session PID\(s\)/);
  assert.match(script, /\$audioSessionRoutes\.Count -ne 3/);
  assert.match(audio, /playbackStartedAtUnixMs/);
  assert.match(audio, /playbackEndedAtUnixMs/);
});

test("Windows audio acceptance correlates sessions with live process membership", () => {
  assert.match(script, /observed_from_unix_ms/);
  assert.match(script, /observed_to_unix_ms/);
  assert.match(script, /Test-AudioProcessMembership/);
  assert.match(script, /WaitForExit\(250\)/);
  assert.match(script, /process_membership/);
  assert.match(script, /timestamped process-membership observations/);
});

test("Windows audio acceptance records the monitored render endpoint", () => {
  assert.match(sessions, /public static string MonitoredEndpointId/);
  assert.match(sessions, /endpoint\.GetId\(out endpointIdPointer\)/);
  assert.match(script, /monitored_render_endpoint_id/);
  assert.match(script, /Monitored default multimedia render endpoint/);
  assert.match(script, /Windows audio-session tracking did not identify its render endpoint/);
});
