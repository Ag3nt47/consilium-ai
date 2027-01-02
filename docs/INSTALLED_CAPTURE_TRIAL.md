# Installed Linux capture trial

The published v0.6.22 AMD64 Debian package was installed in a disposable
profile, using the installer and binary digests in [the installed model
trial](INSTALLED_MODEL_TRIAL.md). The app ran its actual WebKitGTK window on an
isolated authenticated Xvfb display (1460 × 1100). No personal clipboard,
conversation, provider or peer was involved. Automatic updates and council
membership were disabled. The following checks used mouse input, the native
Tauri backend and the resulting attachment files, not frontend fixtures.

| Trial | Observed result |
|---|---|
| Clipboard image | GTK owned a synthetic 40 × 30 opaque RGBA image filled with (34,85,170,255). Pressing the clipboard button in the composer produced a 40 × 30 PNG (119 bytes). ImageMagick sampled the expected pixel. |
| Take screenshot, put Consilium away first | The app hid and returned with a picture of the isolated green desktop, RGB (51,119,85). |
| Cut, cover, attach | The displayed image was cropped by dragging from (400,300) to (800,600), then the cover tool was dragged from (500,400) to (700,500). Add to message produced an 803 × 602 PNG (3,308 bytes). Samples: (20,20) green, (300,250) black, (780,580) green. |

The files were created in that conversation's attachment directory. Neither
image was sent to any AI. The screenshot capture used a single virtual X11
display; it is not evidence for Wayland, the separate screen histories in
PR #840, multi-display operation, Windows or macOS. Windows and macOS
clipboard retests likewise remain open.

To repeat, launch the installed application on a fresh private X11 profile
with no accounts. Create a synthetic clipboard image using Python Gtk 3:

```python
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk, GdkPixbuf
picture = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 40, 30)
picture.fill(0x2255aaff)
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
clipboard.set_image(picture)
Gtk.main()
```

Keep the clipboard owner running, select a synthetic chat and press the
composer's native clipboard-image button. Inspect the attached PNG using
`identify` and `convert`. For the screenshot test, set a known solid color
on the separate Xvfb root window, open Screenshot, leave **Put Consilium
away first** selected, take a picture, crop and cover part of it, then add
it to the message. Check pixels both inside and outside the cover before
sending. Do not run the fixture on a personal clipboard or display.

## Two virtual screens on installed Linux 0.6.24

The installed editor kept a crop and a solid black cover on Screen 1 after
switching to Screen 2, editing and undoing there, and selecting Screen 1
twice. The test inspected the PNG attached to the draft. Nothing was sent.

| Input | SHA-256 |
|---|---|
| Linux AMD64 Debian package | `770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75` |
| Installed executable reporting 0.6.24 | `16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1` |
| Attached PNG (3,308 bytes) | `76d9c6263b9c5cfe1f89e66400ddd44d477100f85890a38f05e6047d6ca0f084` |

The capture backend, editor panel and edit reducer (`screen_shot.rs`,
`ScreenShotPanel.tsx`, `marks.mjs`) match between tag `v0.6.24` and
`8c0c26d`. Only the packaged 0.6.24 app was launched.

### Reproduce in a disposable X11 session

Use a fresh home, XDG directories and Consilium profile, an empty council,
a synthetic chat and an authenticated private Xvfb server. Disable automatic
updates. Run Xvfb with `-screen 0 1460x1100x24 -screen 1 960x720x24`.
Use a display name without a screen suffix. Use only artificial desktops.

```sh
xsetroot -display "$DISPLAY.0" -solid '#337755'
xsetroot -display "$DISPLAY.1" -solid '#2255aa'
```

For this trial a temporary executable named `gnome-screenshot` was first on
the app process's PATH. It used ImageMagick to capture both X11 roots into
the two files the native backend reads. The adapter ran these commands.

```sh
#!/bin/sh
set -eu
[ "$1" = "-f" ]
[ "$2" = "$CONSILIUM_SHOT" ]
import -display "$DISPLAY.0" -silent -window root "$2"
import -display "$DISPLAY.1" -silent -window root "${2%/*}/shot-1.png"
```

Both raw PNGs had exactly one color at the expected dimensions. The app
returned from hiding with both screen buttons visible. The profile's
`screen-shot` directory was empty once the editor loaded and after attachment.

1. In the 1240 × 820 window at (0,0), choose **Screenshot** and **Take the
   picture** with **Put Consilium away first** selected.
2. On Screen 1 drag **Cut to** from (400,300) to (800,600), then **Cover**
   from (500,400) to (700,500).
3. Select Screen 2. The blue screen had no edits. Draw **Mark** from
   (425,340) to (760,580), **Cut to** from (372,235) to (875,565), then
   choose **Undo**. The red mark remained.
4. Select Screen 1 twice and choose **Add to the message**. Check the
   conversation's attachment directory without sending the message.

At this window size the single attached PNG measured 803 × 602. All 80,400
pixels inside the inclusive rectangle (201,201) through (602,400) were
opaque black. All 403,006 others were opaque green. The following check
compares every pixel with that expected export. Supply the attachment path
as the first argument to the Python script.

```python
import subprocess
import sys

path = sys.argv[1]
assert subprocess.check_output(["identify", "-format", "%wx%h", path]) == b"803x602"
rgba = subprocess.check_output(["convert", path, "-depth", "8", "rgba:-"])
green, black = bytes.fromhex("337755ff"), bytes.fromhex("000000ff")
row = green * 803
covered = green * 201 + black * 402 + green * 200
assert rgba == row * 201 + covered * 200 + row * 201
```

This exercises the installed WebKitGTK editor, native file handling and
attachment path with two independent virtual screens. The adapter supplied
the two-file input. Physical multi-monitor capture, stock OS multi-screen
tools, Wayland and macOS still need separate trials. The [installed Windows candidate](https://github.com/Ag3nt47/consilium-ai/actions/runs/53275893653/job/165023916432) passed on one hosted display.

## Windows clipboard acceptance

The [Windows workflow](../.github/workflows/windows-clipboard.yml) checks
the pinned, published 0.6.25 installer in a disposable hosted session. It
runs when its harness changes in a same-repository pull request or by
manual dispatch on main. It replaces the runner clipboard with an invented
bitmap. Do not run the UI driver on a personal computer.

The fixture starts the installed WebView with a fresh profile, one empty
chat and no Council members. Windows UI Automation activates **Attach
clipboard image** and looks for **Remove clipboard-1.png**. The driver
compares all 1,271 pixels against an opaque 41 × 31 blue image with a red
11 × 7 patch in the upper left. After normal window close, the script
checks the same file digest in the original chat and rejects any extra
attachment or chat message. The job log prints a receipt only after these
checks pass. It keeps neither the image nor the chat as an artifact.

A pass applies to the named release and this desktop session. It does
not exercise cancellation during capture, a later build, screenshot
capture or the macOS clipboard.
