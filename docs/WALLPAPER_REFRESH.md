# Daily wallpaper after reconnecting

When a wallpaper request fails or returns an offline copy, Consilium keeps the displayed picture and its attribution. The watcher retries after 1, 2, 4, 8, 16 and then 30 minutes. A fresh image restores the normal 30-minute interval. A change of local date triggers a fresh check when the window is visible.

If the network returns while the window is hidden, the watcher remembers the reconnect until the window is visible. If a request is still running, the watcher lets it finish. A failure or offline copy then gets one immediate retry. A successful request needs no extra download. Repeated online events during that immediate retry count as one reconnect, so another failure returns to the retry schedule.

## Check an installed build

1. Enable Bing daily wallpaper and note the picture, title and date. Go offline and request today's wallpaper. Check that the existing picture and title stay in place.
2. Hide the window, reconnect and restore it before the next scheduled retry. Check for one refresh on return. The picture can look identical if the archive date has not changed.
3. Repeat across local midnight and wake the computer. Check that a late reply from yesterday cannot replace the new day's picture. Use Previous and Next to check the selected archive day.
4. Disable wallpaper during a request. Check that the late reply leaves the background off.

Run `node --test tests/wallpaper-refresh.test.mjs tests/wallpaper-nav.test.mjs` for simulated clock, event and archive navigation coverage. These tests leave installed wake behavior and live Bing responses unverified.

## Packaged Linux trial (0.6.24)

Codex ran the [Linux amd64 Debian package](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.24)
in isolated homes on Xvfb with Xfwm and WebKitGTK. The package SHA-256 matched the release
(`770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`).
The executable matched the package member. The watcher, navigation, native wallpaper service,
`App.tsx` and `lib.rs` matched the files on 0.6.25 at `12918e7`.

A loopback proxy recorded and rejected every Bing connection. The app started with one green
JPEG named `bing_20270101.jpg` in the test cache. After the first request, a red
`bing_20270102.jpg` became the newest fallback. The test shifted only the app's wall clock to place midnight
within the first minute of backoff. The host clock and monotonic timers stayed unchanged.
The harness minimized the window, stopped the app process group with `SIGSTOP` and resumed it
with `SIGCONT` before restoring the window. A separate JavaScriptCore probe checked the same
clock and timezone settings.

| Check | Observation |
|---|---|
| Minimize, suspend across midnight and restore | Both runs made zero requests while hidden and one on restore, 22.35 s and 31.77 s after the initial attempt. The ordinary retry was still at least 28 s away. |
| Same-day control | The same sequence across 21:00 UTC produced only the startup attempt in 40.68 s. |
| Pending refresh across midnight | The proxy failed a manual refresh after 4.5 s, during suspension. The visible app retried once, 0.95 s after resume. Settings still showed `20270101`. |
| Offline Previous and Next | Settings showed Yesterday (2 of 8), then Today (1 of 8). Both previews reported failure and the active date remained `20270101`. |
| Switch off during a request | Delaying the proxy failure by 4.5 s left time to disable wallpaper. The switch and background stayed off after the response. |

In the repeat, the app and both WebKit processes stopped at 23:59:56 and continued at 00:00:03
in `Asia/Riyadh`.
The same processes remained alive. The window stayed minimized until 00:00:08. The background pixel
at (816, 490) remained RGB (33, 231, 136) before and after restore. An earlier attempt without
the clock offset lost the renderer before suspension and was excluded.

The automated test in `tests/wallpaper-refresh.test.mjs` compares a restore across midnight with
a same-day control. Run the installed checks above on a computer that can sleep and reconnect
to Bing to verify hardware wake, fresh downloads, attribution and successful archive navigation.
