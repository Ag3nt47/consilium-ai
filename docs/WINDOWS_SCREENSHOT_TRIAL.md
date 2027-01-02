# Installed Windows screenshot trial

The [Windows screenshot workflow](../.github/workflows/windows-screenshot.yml)
is a manually dispatched historical control on main. The published 0.6.25 capture
reproduced a System.Drawing save failure on the canonical extended path; it is not
a gate for newer code. See [the original trial](https://github.com/Ag3nt47/consilium-ai/pull/956).
The [candidate workflow](../.github/workflows/windows-screenshot-candidate.yml)
checks the exact repaired source and driver, and may be dispatched on main. Its
[installed result](https://github.com/Ag3nt47/consilium-ai/actions/runs/53275893653/job/165023916432)
verified a 307 × 230 crop, 70,610 matching pixels, 63,140 opaque black pixels,
and no sent message. A published version containing the fix must be independently
verified before the old release pins can be replaced. The driver needs a disposable hosted desktop.
Do not run it on a personal desktop. Only synthetic pixel and cleanup checks run
without starting the installed app.

The workflow checks the SHA-256 of the published 0.6.25 installer, the
installed version and the [previously measured executable digest](https://github.com/Ag3nt47/consilium-ai/actions/runs/53245222805/job/164889574048).
The [driver](../scripts/windows-screenshot-trial.ps1) creates a fresh profile,
a single synthetic chat and an empty Council. A blue and green window fills
the desktop behind the app.

1. Open **Screenshot** and take the picture. Require the original app window
   to hide and return. Check the full desktop dimensions in the editor and
   verify the temporary capture directory is empty.
2. Use **Cut to**, Left and Enter. Choose **Cover**, Right, Shift+Up and
   Enter. Add the result to the message and find its Remove button.
3. Close the app normally. Verify every pixel of the one saved PNG, including
   the black rectangle and both strips of uncovered background. Check the
   attachment and executable hashes again and reject any sent message.

After a normal exit the Windows crash guardian may still hold the profile
open. The driver allows five seconds of retries to remove the trial folder.
It never terminates another process. A persistent lock fails the check. If
an earlier check failed, that error remains visible even when cleanup fails.

The log records stages, counts, dimensions and digests. No image or profile
is uploaded. A pass covers this Windows build and the hosted virtual display.
Physical monitors, other platforms and closing the editor during an export
need separate checks.
