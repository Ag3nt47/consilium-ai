# Quick summon

Press **Ctrl+Alt+Space** on Windows or Linux, or **Command+Option+Shift+Space** on macOS. By default Consilium brings its main window forward and focuses your message. The shortcut works while Consilium is running. **Settings → App and updates → Keyboard shortcut** shows the shortcut for your installed version or reports if the system refused it.

On Mac, the extra **Shift** key leaves **Command+Option+Space** available for [Finder search](https://support.apple.com/guide/mac-help/mh26783/mac). Older builds can report that shortcut as available even when Finder takes focus. Check which window has focus before typing.

Turn on **Use a floating prompt for quick summon** to write in a small window above your other apps. Pressing the shortcut again brings back the same unfinished note.

- **Enter** or **Add to draft** adds the note below whatever is in the main composer at that moment. Release Enter to finish adding the note. Moving focus away before release cancels that keystroke. Existing text and attachments stay in place. Review the conversation and recipients there before pressing **Send**.
- **Shift+Enter** starts another line.
- **Escape**, **Cancel** or the window’s close button discards the floating note. The main draft is unaffected.

The note is held in memory. If the main window cannot confirm receipt within five seconds, the note stays open. Check the draft before trying again. An unchanged retry reuses the same offer ID, so a confirmed earlier addition is not repeated or appended to a different chat. Opening a new floating note or editing its text creates a new offer, even if the words are identical. The main window retains only the most recent 64 accepted offers in memory; a reload or restart clears this history. If the floating window cannot open, Consilium brings the main composer forward.

## Desktop checks

With an unfinished draft and an attachment, minimize the main window and press the shortcut. Check the default focus behavior, then enable the floating prompt. Type several lines, summon it again and verify the text remains. Cancel and confirm the original draft is untouched. Repeat and hold Enter while adding. Add the same words in two separately opened prompts and verify both additions appear. With a simulated lost acknowledgement, retry the unchanged note after switching conversations and verify it is not copied into the new draft. Verify the main composer contains both pieces of text plus the attachment and that nothing was sent. Quit with a floating prompt open and check that the process exits.

## Installed Linux regression

On 2027-01-01, Codex tested the [published Linux 0.6.24 package](https://github.com/Ag3nt47/consilium-ai/releases/download/v0.6.24/Consilium-Linux-amd64.deb)
from `6b89a5a`. The DEB matched the release digest
`770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75`.
A private dpkg root reported `install ok installed 0.6.24`. It used ownership
overrides and the host GTK and WebKit libraries, which were absent from the
private package database. The executable reported 0.6.24 and its SHA-256 was
`16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1`.

The default shortcut restored a minimized window from another application and
focused the message box after Tab had moved focus away. With the floating prompt
enabled, holding Enter for 2.4 seconds produced a **human message** in the
disposable conversation. It contained the existing draft, the two-line note
and the clipboard PNG. There were no council members or external recipients.
Checking for repeated keys in the main composer alone did not prevent the send.

The change in `QuickPrompt.tsx` and `quick-prompt.mjs` keeps the editor open
until the matching Enter release. A control change, window blur or composition
clears the pending press. The main composer, native commands and permissions
are unchanged.

### Repeat on a disposable desktop

Use Node 24, Python 3 with PyGObject and GTK 3, xdotool, xprop, xmessage and an
empty, authenticated Xvfb display with a window manager. The trial used Xfwm4,
1460 × 1100 at 1× and the default 1240 × 820 app window. The script controls
the keyboard and clipboard. Use a dedicated test session with no accounts.
Run the two modes separately from the repository root on a fresh display.

```sh
node --test tests/quick-prompt.test.mjs
node scripts/check-installed-quick-summon.mjs /absolute/path/to/consilium --isolated-x11
npm run build
node scripts/check-installed-quick-summon.mjs /absolute/path/to/consilium --isolated-x11 --local-ui
```

The first desktop command tests the bundled UI and should fail on the affected
build. The second uses the trusted local `dist` only in a new temporary
profile, subject to the installed engine's compatibility check. The script
preselects the floating preference in that profile, uses native keyboard and
clipboard input, reads back selected text, and checks both the displayed
attachment and the conversation files. It does not call the draft handlers.

| Check | Candidate result |
|---|---|
| Minimize, focus a second app, summon twice | Same editor and multiline text |
| Escape | Existing composer text unchanged |
| Hold Enter for 2.4 seconds | Original draft plus one note, separated by a blank line |
| Open another prompt and enter the same words | Two separate copies in the draft |
| Attachment and chat history | Same 38 × 25 PNG still displayed and byte-identical. Only system events in chat |
| Close the main window with a prompt open | Process exited successfully and the prompt closed |

The installed engine fingerprint was `d0806d0a69004478`. The trial used a
focused Vite build (`00e6b2c0f49396d5`) with unrelated Mermaid, Three.js,
PDF.js and TypeScript parser imports externalized after the full local build
was killed under memory pressure. Both windows used the candidate source.
Earlier exploratory launches also lost a WebKit renderer and showed a missing
receipt. The cause of that exit is unresolved. This trial does not establish
renderer recovery, cross-platform behavior or acceptance of a new installer.
