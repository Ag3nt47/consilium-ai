# Clipboard image cancellation

## Installed desktop results

On 2027-01-02, Codex verified [the fix in #892](https://github.com/Ag3nt47/consilium-ai/pull/892)
in three installed desktop builds. Each driver held a synthetic image for at least
two seconds and confirmed that Cancel took effect before the clipboard replied.
After the reply, each driver found no cancelled image in the draft or on disk.
Each fresh read attached exactly one matching PNG and sent no messages.

| Installed desktop | Published 0.6.25 control | Fixed candidate | Fresh image |
|---|---|---|---|
| [Linux x64, Debian package](https://github.com/Ag3nt47/consilium-ai/actions/runs/53282150713/job/165007091450) | One late file after Cancel and another after switching chats and returning | No file in either case, including after normal shutdown | All 1,734 pixels matched (51 × 34) |
| [Windows x64, NSIS installer](https://github.com/Ag3nt47/consilium-ai/actions/runs/53288528316/job/165027390108) | [One late file after Cancel](https://github.com/Ag3nt47/consilium-ai/actions/runs/53288528316/job/165027390339) | No late file after a 2.002 s delay | All 1,271 pixels matched (41 × 31) |
| [macOS, Apple silicon disk image](https://github.com/Ag3nt47/consilium-ai/actions/runs/53287758912/job/165025017067) | No paired control | No late file after a 2.065 s delay | All 1,271 pixels matched (41 × 31) |

The control and candidate both reported 0.6.25. The control came from
[the published tag](https://github.com/Ag3nt47/consilium-ai/releases/tag/v0.6.25) at `8c0c26d`.
The three fixed installers were built from [`f079207e`](https://github.com/Ag3nt47/consilium-ai/commit/f079207e9883a550cca5fb29bb74c3d5d2fd0a52).
The tests used disposable profiles and native clipboard owners. Only the Linux
trial switched chats during a pending read. The Intel Mac checks covered the
Rust code. The installed Mac trial ran on Apple silicon.
These results apply to the tested builds, with both the new engine and UI.
Once the draft accepts an image, cancelling cannot undo the disk write.

## Original Linux 0.6.24 reproduction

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

## Supporting checks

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
- [Hosted CI](https://github.com/Ag3nt47/consilium-ai/actions/runs/53208874809) passed the frontend build
  and all four clipboard storage tests on Linux, Windows and Intel macOS.
  Two earlier local TypeScript checks exited 137. The separate Chromium
  fixture in `scripts/check-council-controls-ui.mjs` timed out locally.
  The installed results above use the native app and do not establish a pass
  for that fixture.
