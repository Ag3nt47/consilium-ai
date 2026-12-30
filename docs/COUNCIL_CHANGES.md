# What the council changed, side by side

The panel "What changed" (Control Room, or `?changes=1` in the browser demo) shows the files of a
change with the old version on the left and the new one on the right. It reads four places:

| Place | What is compared |
|---|---|
| Not committed yet | The project folder with its last commit |
| Branches | An AI's own copy, or any other branch that is not merged, with where it left the main line |
| Missions | The two restore points around a mission |
| Commands | The folder just before and just after one command box |

The first three are read from Git when the panel asks. For commands, Consilium has to look before
and after, so that part has a switch, **Keep what each command changed** (`command_changes`), which
is off until you turn it on. What it keeps lies with the conversation's files and goes with them.

- The panel changes nothing. Merging, keeping and undoing stay where they were.
- A path or branch name from the window is only compared with what Git lists.
- Long files are cut, and the panel says so. Files that are not text are named, not shown.
- Another program that writes to the folder while a command runs is counted with that command.

Code: `src-tauri/src/council_changes.rs`, `src/features/council-changes/`.
