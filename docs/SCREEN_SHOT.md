# Screenshots

**Screenshot** beside the message box takes a picture of the screen with the program the system
already has: `screencapture` on macOS, PowerShell on Windows, and on Linux the first of grim,
GNOME Screenshot, Spectacle, scrot, maim or ImageMagick that is there. If there is none, the panel
says which would do. You can hide Consilium's window for the moment of the picture.

The picture opens in an editor. **Cut** keeps a part, **Cover** paints over what nobody should see,
**Mark** draws a frame. All three work with the mouse and with the keyboard. "Add to the message"
attaches the result; what was cut or covered is not in it. No AI has the picture until you send the
message. The file the system wrote is deleted as soon as it is read, and one that a crash left behind goes with the next picture.

Changing conversations clears the screenshot editor. Closing it while the PNG is still being
prepared discards the export. Once the composer has accepted the file for saving, closing the
editor does not undo the save. You can remove the attachment from the draft before sending.

Tested on Linux with an X screen and on a [hosted Windows desktop](https://github.com/Ag3nt47/consilium-ai/actions/runs/53275893653/job/165023916432) using the 0.6.27 candidate from #972. Wayland, macOS and a published Windows build with the fix still need trials.

macOS asks once for permission to record the screen. Without it the picture holds only the desktop.

`?screenshot=1` opens the editor in the browser demo with an invented picture.
Code: `src-tauri/src/screen_shot.rs`, `src/features/screen-shot/`.
