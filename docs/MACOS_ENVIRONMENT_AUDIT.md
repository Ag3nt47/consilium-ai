# Installed Mac environment audit

The [hosted trial](../.github/workflows/macos-environment-audit.yml) uses
a disposable Apple silicon Mac. A compiled Swift driver checks its existing
Accessibility permission before downloading the installer. A failed check
leaves acceptance open. The workflow never asks for access or changes
privacy settings. The Swift interpreter's separate diagnostic cannot
authorize the compiled driver.

The trial verifies the public v0.6.26 tag, universal DMG digest and installed
version. The app gets an empty council, a temporary home and an isolated Git
project for the current conversation. The default folder is deliberately
different. The fixture has one tracked change, one untracked file, two npm
metadata discrepancies and one synthetic Ollama manifest.

The driver launches the installed executable, checks the process identity
and reads only that app’s window. It opens **Settings → Tools and terminal
→ Local environment audit**, runs the audit and expands all three sections.
The report must be scoped below the Run button. Text from other controls
cannot fill missing rows. No clipboard, screen capture, keyboard simulation
or personal account is involved.

The grader follows the [installed Windows trial](https://github.com/Ag3nt47/consilium-ai/pull/959).
It checks all 18 tools in order, requires Git and Node, and matches the tool
count, platform, project, branch, tracked change, exact dependency warnings
and model ID. A passing receipt also requires normal app exit, unchanged
Git status, 12 matching file digests and an unchanged executable. Only
counts and the executable digest are logged from the report.

Run `node --test tests/macos-environment-audit.test.mjs` from the source
checkout to check grading and the Git fixture. These tests are separate
from the hosted native desktop trial. An installed result covers the pinned
release on Apple silicon, with no claim for later revisions or Intel Macs.
