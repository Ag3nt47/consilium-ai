# Installed Windows screenshot trial

The [Windows screenshot workflow](../.github/workflows/windows-screenshot.yml)
runs for changes to this fixture in same-repository pull requests to main,
or by manual dispatch on main. The driver needs a disposable hosted desktop.
Do not run it on a personal desktop. Only the synthetic pixel test can run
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

The log records counts, dimensions and digests only. No image or profile
is uploaded. A pass covers this Windows build and the hosted virtual display.
Physical monitors, other platforms and closing the editor during an export
need separate checks.
