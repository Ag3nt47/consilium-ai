# Daily wallpaper after reconnecting

When a wallpaper request fails or returns an offline copy, Consilium keeps the displayed picture and its attribution. The watcher retries after 1, 2, 4, 8, 16 and then 30 minutes. A fresh image restores the normal 30-minute interval. A change of local date triggers a fresh check when the window is visible.

If the network returns while the window is hidden, the watcher remembers the reconnect until the window is visible. If a request is still running, the watcher lets it finish. A failure or offline copy then gets one immediate retry. A successful request needs no extra download. Repeated online events during that immediate retry count as one reconnect, so another failure returns to the retry schedule.

## Check an installed build

1. Enable Bing daily wallpaper and note the picture, title and date. Go offline and request today's wallpaper. Check that the existing picture and title stay in place.
2. Hide the window, reconnect and restore it before the next scheduled retry. Check for one refresh on return. The picture can look identical if the archive date has not changed.
3. Repeat across local midnight and wake the computer. Check that a late reply from yesterday cannot replace the new day's picture. Use Previous and Next to check the selected archive day.
4. Disable wallpaper during a request. Check that the late reply leaves the background off.

Run `node --test tests/wallpaper-refresh.test.mjs tests/wallpaper-nav.test.mjs` for simulated clock, event and archive navigation coverage. These tests leave installed wake behavior and live Bing responses unverified.
