# Delayed clipboard image after Cancel on Linux 0.6.24

The released AMD64 Debian executable (SHA-256
`16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1`)
ran with two synthetic chats, no Council members, an isolated home and an
authenticated Xvfb desktop. A Gtk 3 selection owner advertised `image/png`
and delayed its reply by two seconds. The composer showed **Attaching
clipboard image…**. Pressing its × removed that indicator before the owner
supplied the image. The original chat still gained a 125-byte PNG, 51 × 34
pixels, matching the generated solid RGB (183, 20, 85). Neither chat logged
a human message. The process received SIGKILL after the file was saved,
so this run does not establish the final state of the window.

To reproduce, use an [isolated X11 desktop](INSTALLED_CAPTURE_TRIAL.md)
with a synthetic Gtk selection owner. After importing Gtk, Gdk and GdkPixbuf:

```python
import time
owner = Gtk.Invisible()
owner.realize()
picture = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 51, 34)
picture.fill(0xb71455ff)

def supply(widget, data, info, stamp):
    time.sleep(2)
    data.set_pixbuf(picture)

owner.connect("selection-get", supply)
Gtk.selection_add_target(owner, Gdk.SELECTION_CLIPBOARD,
                         Gdk.Atom.intern("image/png", False), 0)
assert Gtk.selection_owner_set(owner, Gdk.SELECTION_CLIPBOARD, Gdk.CURRENT_TIME)
Gtk.main()
```

The candidate keeps one image in memory until the requesting draft accepts
it. A cancelled or superseded read must leave no file. Repeat after switching
away and back, then try a fresh read and expect one matching file. The
decision ends when the draft accepts the image and saving starts. Removing a
saved attachment from a draft does not erase an existing disk file. Both the
updated desktop engine and UI are required for deferred saving. An installed
candidate retest, Windows and macOS remain open.

## Candidate verification and limits

- Four standalone Rust tests exercised the actual in-memory storage module.
  They checked cancellation, single use by the originating chat, late replies
  and expiry. The desktop serializes image reads and encoding. A retry replaces
  the previous reservation. An unanswered result expires after 60 seconds.
  The cleanup task drops its buffer and the save path also checks the deadline.
- A temporary Node harness ran the actual `attachClipboardImage` function
  from `App.tsx` with deferred native replies. Switching away and back and
  cancelling requested discard. A fresh retry requested one save. A late
  error stayed silent and an older engine's attachment remained usable.
  Four attachment batch tests and the cross-platform command check passed.
- The full browser fixture in `scripts/check-council-controls-ui.mjs` now
  checks the save decisions. Local Chromium verification timed out and two
  local TypeScript checks exited 137. Hosted frontend and native checks,
  the full browser case and an installed candidate trial are still required.
  These tests do not show that an already accepted write can be undone.
