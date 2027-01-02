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

## Installed Linux trial

Codex tested the Debian amd64 package of Consilium 0.6.24 on Debian 13. The
private installation and the executable read directly from the DEB had the
same SHA-256 digest. The package identified itself as 0.6.24.

| Artifact | SHA-256 |
| --- | --- |
| DEB | `770178878151d2c7d17b15f7ef5dd45b26201c791b433f1436070bd56ea37f75` |
| Executable | `16a8ea0e2f0d494dd1532b2131de85c11c8dfcd82e88de6ff1ca979c7380b0e1` |

The installed WebKitGTK window ran on an authenticated virtual display.
The new profile had an empty council, no linked computers, automatic
approval off and only the deconstruction feature enabled. The fixture
used invented files and package names. No model, key or package install
was needed.

### Project map and command analysis

In a folder named `project`, create a JavaScript module package with
`"type": "module"`, a test script of `node src/main.js` and just
`pigment` version `1.0.0` listed as a dependency. Use these inputs
to repeat the trial. Keep each import on its own line.

| Input | Contents |
| --- | --- |
| `src/main.js` | Import `label` from `./display/label.js` and print `label(4)`. |
| `src/display/label.js` | Import `double` from `../lib/double.js` and export `label = x => 'navy ' + double(x)`. |
| `src/lib/double.js` | `export const double = x => x * 2;` |
| `src/left/red.js` and `src/right/blue.js` | Import each other by relative path, with one export in each file. |
| `src/extras/paint.js` | Import `pigment`, `thinner` and `./missing.js`. Leave the relative file absent. |
| `docs/guide.md` | One heading. |

Add a dummy `.env`, a symlink from `shortcut.js` to `src/main.js` and a
file under `node_modules/fake`. Open a conversation in that project and
send `/deconstruct`. Journal events 3–4 and 13–14 recorded the two
runs around the copy check below. The first saved map had eight files,
14 lines and eight parts. The second chat summary repeated those totals.

- Four links each named the importing and imported file. The main chain
  placed the library, display and entry point at levels 0, 1 and 2.
  The other two links formed one cycle, between red and blue.
- The saved map listed `pigment`, reported `thinner` as unlisted and
  recorded `./missing.js` as unresolved. It also recorded the test
  command. The omitted items were one secret-named file, one symlink
  and the `node_modules` folder.
- In the same chat, events 6–7 covered the command below. The reply
  identified a file write, the conditional read, the pipe to the
  counter and the unknown final program. It warned that the effect
  of `paintmaze` was unknown. There was no `canary.txt` anywhere
  in the trial directory. All ten original regular files still matched
  their initial SHA-256 digests.

```text
/deconstruct `printf navy > canary.txt && cat canary.txt | wc -c && paintmaze`
```

### Selective copy and build

1. Send `/reassemble only src/main.js`. The preview listed four files.
   With approval pending, change the multiplier from 2 to 3. Approving
   that request left no copy and named the changed dependency
   (events 8–12).
2. Restore the original bytes, map the project again, and request the
   same selection. The destination was still absent before the new
   approval. After approval the app reported no broken local links
   (events 15–19). The folder held only the manifest, the three modules
   in the entry point's chain and `REASSEMBLY.md`. All four copied
   inputs compared byte for byte equal to their originals.
3. In a separate terminal, check the reviewed copy. With Node 24.24.0
   and Rolldown 1.5.1 already available, the direct and bundled
   executions each printed `navy 8`. Consilium did not run the build.

```sh
cd project/reassembled/project
node src/main.js
rolldown src/main.js -o main.mjs
node main.mjs
```

This verifies the bounded map and command analysis in Document 1,
Phase 19. The webview stopped responding after the copy receipt.
The workspace disconnected during a separate 4,001-file retry, so this
trial makes no claim about the installed limit warning or long-running
stability. Installed image selection, other binary formats and rebuilding
for a different goal remain outside this result.

The Git blobs for `chat_commands.rs`, all seven files in
`src-tauri/src/deconstruct/`, the panel, `map.mjs` and its Node test
matched across `v0.6.24`, main `8c0c26dc` and candidate `c8a5229d`.
Only the 0.6.24 package ran in this trial.

## Installed Linux image selection

On January 2, 2027 the [installed trial](https://github.com/Ag3nt47/consilium-ai/actions/runs/53288626125/job/165027695527) ran the published 0.6.26 DEB on Ubuntu 24.04 with WebKitGTK 2.52.6. The [workflow](../.github/workflows/linux-deconstruct-images.yml) checks the release commit, package digest, installed version and executable digest. The [driver](../scripts/linux-deconstruct-images.py) uses the installed window on a disposable display, with no Council members and only loopback networking.

1. The Control Room mapped two HTML pages. Choosing only `index.html` showed one file by default. **Include referenced images** added one PNG, JPEG, GIF and WebP file. The PNG was referenced twice and counted once.
2. Replacing the GIF with a different image of the same size invalidated the preview. No approval request or output folder appeared. **Refresh preview** produced a new list. The driver independently checked the request's folder, selection, five files, four images, 693 bytes, digest and complete approval text before pressing **Approve** once.
3. The folder contained the selected HTML page, the four reviewed images and `REASSEMBLY.md`. Each copied input matched its reviewed bytes and had no execute bits. The app left out the other page and its image, a bad header, an oversized image, a symbolic link, a secret-named image and an unsupported binary file. The source and output checks passed again after the window closed.

This covers the four supported raster formats. Other binary formats remain outside the copy. The trial did not ask the Council to rebuild the project for another purpose.
