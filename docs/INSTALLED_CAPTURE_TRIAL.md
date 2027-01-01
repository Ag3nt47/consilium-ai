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
