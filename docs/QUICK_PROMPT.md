# Quick summon

Press **Ctrl+Alt+Space** on Windows or Linux, or **Command+Option+Space** on macOS. By default Consilium brings its main window forward and focuses your message. The shortcut works while Consilium is running. **Settings → App and updates → Keyboard shortcut** reports if the system refused the shortcut.

Turn on **Use a floating prompt for quick summon** to write in a small window above your other apps. Pressing the shortcut again brings back the same unfinished note.

- **Enter** or **Add to draft** adds the note below whatever is in the main composer at that moment. Existing text and attachments stay in place. Review the conversation and recipients there before pressing **Send**.
- **Shift+Enter** starts another line.
- **Escape**, **Cancel** or the window’s close button discards the floating note. The main draft is unaffected.

The note is held in memory. If the main window cannot confirm receipt within five seconds, the note stays open. Check the draft before trying again. An unchanged retry reuses the same offer ID, so a confirmed earlier addition is not repeated or appended to a different chat. Opening a new floating note or editing its text creates a new offer, even if the words are identical. The main window retains only the most recent 64 accepted offers in memory; a reload or restart clears this history. If the floating window cannot open, Consilium brings the main composer forward.

## Desktop checks

With an unfinished draft and an attachment, minimize the main window and press the shortcut. Check the default focus behavior, then enable the floating prompt. Type several lines, summon it again and verify the text remains. Cancel and confirm the original draft is untouched. Repeat and hold Enter while adding. Add the same words in two separately opened prompts and verify both additions appear. With a simulated lost acknowledgement, retry the unchanged note after switching conversations and verify it is not copied into the new draft. Verify the main composer contains both pieces of text plus the attachment and that nothing was sent. Quit with a floating prompt open and check that the process exits.
