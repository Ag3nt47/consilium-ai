# Review project memory

Open a local conversation with a selected project folder, then go to **Settings → AI permissions → View and edit project memory** or **Control Room → Project memory → View and edit**. Check the folder shown before opening a note.

| Note | File | What belongs here |
|---|---|---|
| Project brief | `memory/projectbrief.md` | Goals and limits |
| Technical notes | `memory/techContext.md` | Tools, build steps and tests |
| Current work | `memory/activeContext.md` | Current progress and next steps |
| Decisions | `memory/decisionLog.md` | Choices and reasons |

Only existing files open here. If a file is missing, create it in your project editor first. Opening a note creates no project files and never asks an AI to do anything. Turning **Keep a project memory** off still lets you edit your files. The switch controls AI use. While it is on, extracts may go to local and cloud AIs. Keep secrets out of these notes. Human edits are saved as entered.

## Save a change

Edit one note at a time and choose **Save note**. Nothing is saved as you type. **Discard…** and closing with unsaved edits both ask first. The editor preserves uniform line endings and accepts up to 512 KiB of UTF-8 text. It refuses redirected notes, temporary chat folders, mirrored conversations and night jobs.

The app checks the saved project assignment, folder and file revision again on save. A detected change leaves the draft open. Choose **Compare with file** to see the latest text alongside your draft. Copy your changes before discarding the draft, then merge them into the latest version and save again. If you changed projects, return to the original project first.

The app serializes saves with its own project editor and memory appends under the same profile. Other programs can still edit the file in the short interval between the final revision check and atomic replacement.

Changing the first line under the project brief title can affect a [reviewed onboarding goal](AI_ONBOARDING.md). Preview the new goal and approve it again if you still want it highlighted.
