# Deconstruct and reassemble

Off until you turn on **Deconstruct and reassemble** (Settings, Tools, or the Control Room).

## In the chat

| Message | What happens |
| --- | --- |
| `/deconstruct` | Maps the conversation's project |
| `/deconstruct src for a rewrite in Go` | Maps one folder of it, with a goal |
| `/deconstruct owner/name` | Maps a GitHub repository. If it is not here yet, a card asks before it is fetched |
| `/deconstruct` with attached files | Maps those files |
| `/deconstruct` and a command in backticks | Takes the command apart without running it |
| `/reassemble [map] [only part, part] [for goal]` | Shows the build order, then asks whether to copy the parts |

Only the project folder, repositories fetched before and attached files are read. A path to anywhere else is refused.

## What a map holds

Files, parts, the links between them, circles, packages from the project's own lists, packages named in the code but on no list, and the commands the project says it has. Links come from reading import lines, not from a compiler, so a file that is loaded by a name made up at run time is missed. Languages that are counted but not followed are named on the map.

Reading stops at 4,000 files, 48 MB or 20 seconds, and the map then says that it is not complete. Files that hold secrets by their name are never opened. Symbolic links are not followed. Folders that usually hold what a tool made (`node_modules`, `build`, `dist`, `target`, `vendor` and the like) are passed over and named on the map.

The AIs of that conversation are told the map in at most 1,700 characters, also those that cannot open the files.

## Refresh a GitHub copy

When a new download is requested, Consilium keeps the last inspection copy available while Git fetches a shallow copy into a separate directory. A second download for the same destination waits for a new request. If Git fails or the result has no Git directory, the temporary copy is removed. If the replacement cannot be renamed into place, Consilium tries to restore the old directory and reports its backup path if that fails.

An isolated Linux test used the application’s repository and process code with a temporary data directory. It fetched [octocat/Hello-World](https://github.com/octocat/Hello-World) twice at commit `7fd1a60`. Making the trust store unavailable caused the next fetch to fail. The previous README remained byte-for-byte identical and the partial folder was gone. Four offline tests also checked the parser, inspection, interrupted fetches, concurrent attempts and unrelated folders. This trial did not run a desktop conversation or install the downloaded project.

## The copy

`/reassemble` adds whatever the chosen parts lead to. The card names the new folder, the number of files, the size and a checksum of the list. The copy goes only into a folder that is not there yet. A file that changed since the map stops it. Afterwards the copy is read again and links that lead nowhere are named. `REASSEMBLY.md` in it says where the files come from, their licence, what they need and in which order to read them. The default copy includes only mapped text files up to 512 KiB each. Nothing runs or installs automatically.

## Include referenced images

In **Put together**, select **Include referenced images** to inspect the local pictures named by your selection. The preview shows the files and sizes before you request a copy. Use **Refresh preview** if you edit the images. The new approval lists the total file count, image count, size and checksum. Consilium compares that checksum with your preview before requesting approval and again before copying. If the source changes during the copy, the incomplete folder is removed.

Consilium checks at most 128 distinct referenced PNG, JPEG, GIF or WebP paths in name order. The limits are 2 MiB per image and 8 MiB read in total, including files that fail the header check. It skips links, hidden paths and names reserved for secrets. It checks file headers without decoding images. A matching header does not guarantee a usable image. Copies retain all original bytes, including photo metadata. Other formats and files beyond the limits stay out of the copy. The chat command keeps its text-only behavior.

Maps are kept in `deconstructions` in the data folder, the newest 40.
