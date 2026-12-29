# App harness

## Run a harness from the Council

Open **Modules → Harness pilots** or **Add → Add New Harnesses**. Choose **Game Development** to implement and playtest a feature,
**Code Analysis** to request a review without edits, or **Create custom harness** to save your own
instructions. You can also select an app or catalogue entry. Use **Choose Pilot Ai** on the harness
to pick a configured cloud or local AI, then select **Add to Council**. You can leave the pilot
unassigned and choose one later.

To set several at once, open **Assign one pilot across harnesses**. Choose a pilot to preview how
many cards will be added or updated. **Apply assignments** adds missing cards and fills empty
assignments. Enable **Replace existing pilot assignments** to change other pilots too. These choices
include app cards, even for apps you have yet to install. Saving assignments does not enroll an AI,
start a model or send a request.

Every app under **Settings → Tools and terminal → App harness** has the same picker. Selecting
a pilot there adds the harness to the Council or updates its existing row. You can save a pilot
before installing an app. Use **Refresh apps** after installing software or adding an adapter.
An app needs a detected installation and a command adapter to run.

Use **Red Team AI** cards (**Run** / **Manage**) to run Red Team AI catalogue harnesses through
any configured cloud or local pilot, or use **Red Team AI → Defensive Review** to examine existing
findings in isolation. Remove sensitive information before pasting up to
12,000 characters into **Defensive Review**. **Review evidence** sends the pasted text and fixed review instructions to the
selected provider using Chat access. Consilium leaves out conversation history, project files,
attachments and shared memory. Provider privacy and account settings still apply. The answer appears
as plain text in the dialog. Copy any results you want to keep before editing or closing it.
**Stop review** cancels the request. Reviews time out after five minutes. **Defensive Review** does not launch
catalogue tools or run commands from reports.

In **Council → Harnesses**, hover over the harness or activate **Choose Pilot Ai** with a click or
Enter. The menu groups configured AIs by cloud and local and shows their current access. Select an AI
to open the task form. **Run or manage** keeps the previous assignment. **No pilot assigned**
clears the choice for just that harness. Escape closes the menu without changing the pilot.
For ordinary harnesses, enter a task and select **Run harness**. The task and instructions
appear in the shared chat. The regular message draft, attachments and AI selections stay in place.

Start a run in an idle chat on the computer that owns it. General-purpose harnesses and
**Defensive Review** can save a configured cloud or local AI as a pilot before it joins the
Council. If the pilot has not joined, use **Add [AI] to Council** in the harness and confirm.
Selecting **Run harness** or **Review evidence** starts a switched-off local pilot after checking
available memory. If memory is short, choose **Cancel** or **Start anyway**. Closing the panel
during startup cancels the request. A model that already started can stay on.
**SwitchBlade** can use a cloud or local pilot for an explicit run.
App adapters require a project folder and at least **Edit project** access. Normal command approvals
and access settings still apply. Without a project, the other workflows can use the text in the chat.

Each computer remembers its own harnesses and chosen AIs. Use **Edit** to change custom instructions
or **Remove** to take a harness off the Council. These actions leave past messages and installed
apps intact.

## How app adapters work

The app harness lets the AIs in a conversation drive creative, engineering and game software on
your computer, in the background wherever the app has a way to do that: Blender, ffmpeg, Godot, Unreal Engine, Unity,
DaVinci Resolve, FreeCAD, OpenSCAD, ImageMagick, Inkscape, GIMP, MLT (Kdenlive and Shotcut
projects), Krita, LibreOffice, After Effects renders, AutoCAD scripts, and any app you describe
yourself.

There is one engine in Consilium and one small **adapter** for each app. An adapter is data, not
code. Every adapter answers the same five questions:

1. Is the app installed, and which version?
2. What can it do (import, render, export, build)?
3. How is it handed a script or a file?
4. How does the result come back (a file, a picture, a log)?
5. What should you know before approving?

The AIs then work the same way against every app: an AI writes a script to a file in the project
folder, shows it, and puts the command in a command box. You approve it like any other command,
the app runs it, and the output comes back into the conversation. Adding an app means adding an
adapter file, not changing Consilium.

## What Consilium does, and what it never does

- It **looks** for each app: program names on the search path and whole paths in the places the
  app's installer uses. Only whether a file is there is checked.
- It **asks a built-in app its version** (`blender --version`, `ffmpeg -version`,
  `godot --version`, and FreeCAD, ImageMagick, Inkscape, GIMP and MLT the same way), with a
  four-second limit. The names and arguments of those are compiled into Consilium. The other
  built-in apps are never started: their version is read from the install folder's name when it has
  one, and is otherwise shown as not known.
- It **never starts a program that one of your own adapter files names**, not even to ask its
  version. A file dropped into a folder must not be a way to run a program without an approval.
- It **tells the AIs** which apps were found, with the exact command form for each.
- It **shows you** the same list in Settings → Tools and terminal → App harness.
- It **runs no script and no app to do work**. That only happens in a command box, under the
  approvals, Auto-run rules and administrator rules you already have.
- It **installs nothing**. An app that is not installed is not mentioned to the AIs. Installing one
  stays the separate install request (`REQUEST:` with `INSTALL_COMMAND_JSON`) described in the
  tool list.

Consilium looks once when it starts and again when you press **Refresh**. It does not look on
every message.

## The doors

An adapter says which door it uses. They are listed here from the most dependable to the least:

| Door | `door` value | Meaning |
| --- | --- | --- |
| The app's own scripting | `scripting` | The app runs a script in its own scripting language (Blender Python, Unreal Python, Unity batch mode, Resolve scripting). |
| Its command line | `command-line` | The app does one job from a command and ends (ffmpeg, Godot with no window). |
| A remote-control interface | `remote-control` | The running app listens for requests (obs-websocket). Described only: Consilium has no command form for it. |

Screen control (clicking through an app's windows) is not part of the harness.

## Built-in adapters

These ship inside Consilium, in `src-tauri/builtin-adapters/`. `{script}`, `{input}` and `{output}`
stand for paths the AI fills in.

| App | Door | Command form | Version | Tried when written |
| --- | --- | --- | --- | --- |
| Blender | scripting | `blender --background --python-exit-code 1 --python {script}` | asked with `--version` | The script side was run with Blender's Python module (bpy 5.3.1). The `blender` command line itself was not run. |
| ffmpeg | command line | `ffmpeg -hide_banner -nostdin -n -i {input} {output}` | asked with `-version` | Run on a real job (ffmpeg 6.1.1 on Linux). |
| Godot | command line | `godot --headless --script {script}` | asked with `--version` | Not run. Godot 4 arguments. |
| Unreal Engine | scripting | `UnrealEditor-Cmd {input} -run=pythonscript -script={script}` | from the folder name (`UE_5.4`) | Not run. |
| Unity | scripting | `Unity -batchmode -quit -projectPath {input} -executeMethod ConsiliumHarness.Run -logFile {output}` | from the folder name (`2022.3.45f1`) | Not run. |
| DaVinci Resolve | scripting | `fuscript -l py3 {script}` | not known | Not run, and **unverified**: see below. |
| OBS Studio | remote control | none (obs-websocket on `ws://127.0.0.1:4455`) | not known | Not run. Described only. |
| FreeCAD | scripting | `freecadcmd {script}` | asked with `--version` | Run: a bracket saved as a project, STEP and STL (1.0.2 on Linux). |
| OpenSCAD | scripting | `openscad -o {output} {script}` | from the folder name when it has one | Run: a bracket to STL, 3MF and PNG (2021.01 on Linux). |
| ImageMagick | command line | `magick {input} {output}` | asked with `-version` | Run: pictures layered, resized and converted (7.1.2 as `magick` and 6.9.12 as `convert`, on Linux). |
| Inkscape | command line | `inkscape {input} --export-filename={output}` | asked with `--version` | Run: SVG to PNG, PDF, EPS and EMF (1.2.2 on Linux). |
| GIMP | scripting | `gimp-console -i -b -` with the script on standard input | asked with `--version` | Run: a picture made and saved as XCF, PNG and JPEG (2.10.36 on Linux). GIMP 3 was not run. |
| MLT | command line | `melt {input} -consumer avformat:{output}` | asked with `--version` | Run: a two-second MP4 with sound (7.22.0 on Linux). |
| Krita | command line | `krita {input} --export --export-filename {output}` | not known | Run: PNG to KRA and back, and to JPEG (5.2.2 on Linux). |
| LibreOffice | command line | `soffice --headless --convert-to pdf --outdir {output} {input}` | not known | Run: a document, a sheet and a drawing to PDF, DOCX, XLSX and PNG (24.2.7 on Linux). |
| After Effects | command line | `aerender -project {input}` | from the folder name (`2025`) | Not run. Windows and macOS only. |
| AutoCAD | scripting | `accoreconsole /i {input} /s {script}` | from the folder name (`2025`) | Not run, and **unverified**: see below. Windows only. |

Notes on each:

- **Blender**: `{script}` is a Python file that uses `bpy`. `--python-exit-code 1` makes a Python
  error end the run with exit code 1. A working example is
  [`examples/app-harness/blender-scene.py`](../examples/app-harness/blender-scene.py): it makes a
  cube, exports it as glTF and renders one small PNG.
- **ffmpeg**: there is no script. An option goes before the path it applies to. `-nostdin` is
  there because a command box has no terminal to type into. `-n` never replaces an output file
  that exists; ffmpeg 6.1.1 then says the file already exists and still ends with exit code 0, so
  the last lines of its output have to be read.
- **Godot**: `{script}` is a GDScript file that extends `SceneTree` and calls `quit()`. To work
  inside a project, `--path` and the project folder go before `--script`.
- **Unreal Engine**: `{input}` is the project's `.uproject` file. The project needs the Python
  Editor Script Plugin switched on. The script runs with no editor window.
- **Unity**: `{input}` is the project folder and `{output}` the log file. The script is a C# file
  saved in the project as `Assets/Editor/ConsiliumHarness.cs` with a `public static void Run()`.
- **DaVinci Resolve**: found by its script host, `fuscript`. Resolve must already be running with a
  project open. The language argument (`-l py3`) is written from memory and was not checked
  against a Resolve install, so this adapter is marked `unverified` and says so wherever it is
  shown. If the argument is refused, run the script with Python 3 after setting
  `RESOLVE_SCRIPT_API`, `RESOLVE_SCRIPT_LIB` and `PYTHONPATH` as Resolve's scripting README says.
- **OBS Studio**: the WebSocket server is off until you turn it on in OBS (Tools → WebSocket Server
  Settings). Its password is yours: a script reads it from a place you choose, never from the
  conversation.

- **FreeCAD**: `{script}` is a Python file that uses `FreeCAD` and `Part`. FreeCAD imports it, so a
  `__name__ == "__main__"` check skips the work. When a script fails, FreeCAD runs it a second time
  and still ends with exit code 0, unless the script catches the error and calls `sys.exit(1)`.
  [`freecad-bracket.py`](../examples/app-harness/freecad-bracket.py) shows this.
- **OpenSCAD**: `{script}` is a `.scad` file. `-D name=value` before `-o` changes a size without
  editing the file. On Linux with no display, 2021.01 crashes when it draws a PNG; STL and 3MF work.
  Its version is not asked: it prints it on its error output, which Consilium does not read. Example:
  [`openscad-bracket.scad`](../examples/app-harness/openscad-bracket.scad).
- **ImageMagick**: what to do goes between the two paths, as in
  `magick photo.png logo.png -gravity center -composite out.png`. Version 7 is one program,
  `magick`. Version 6, still common on Linux, calls the same thing `convert`, and Consilium uses that
  name on Linux and macOS when there is no `magick`. On Windows `convert` is a disk tool that belongs
  to Windows, so there only `magick` is looked for.
- **Inkscape**: these are version 1 arguments. `--actions=` goes between the two paths to change the
  drawing first. Inkscape ends with exit code 0 even when it wrote nothing. On Windows the adapter
  names `inkscape.com`, which a terminal waits for; it does not wait for `inkscape.exe`.
- **GIMP**: the script is Script-Fu, read from standard input: `gimp-console -i -b - < script.scm`,
  or `Get-Content script.scm | & "…gimp-console-3.0.exe" -i -b -` in PowerShell. Its last line must be
  `(gimp-quit 0)`, or GIMP waits until the command box stops it. A line that fails is only reported
  in the output. GIMP 2.10 and 3 name some procedures and arguments differently, so a script is
  written for one of them; the example
  [`gimp-poster.scm`](../examples/app-harness/gimp-poster.scm) is for 2.10.
- **MLT**: `melt` is the program that Kdenlive and Shotcut render with, and both install a copy.
  `{input}` is an MLT XML file, a project of theirs, or a clip. Without `-consumer` it opens a window.
  It ends with exit code 0 when it cannot read `{input}`. Only an MLT XML file was run, not a saved
  Kdenlive or Shotcut project. Example:
  [`melt-title.mlt`](../examples/app-harness/melt-title.mlt).
- **Krita**: exports a painting that exists; nothing is painted. No window opens, but on Linux Krita
  does not start without a display.
- **LibreOffice**: `{output}` is a folder, and `pdf` can be another ending. It ends with exit code 0
  even when nothing was converted.
- **After Effects**: `aerender` is the renderer Adobe ships beside the app, and it opens no window. It
  renders a project's render queue as it was saved. To render one composition, add `-comp`, its name,
  `-output` and a path. It does not make or change a project.
- **AutoCAD**: `accoreconsole` is AutoCAD's own program with no window, on Windows only. `{script}` is
  a `.scr` file of commands. Its arguments are written from memory and were not checked against an
  AutoCAD install, so this adapter is marked `unverified` too.

The apps marked as run were run on Linux, and FreeCAD, OpenSCAD, ImageMagick 6, Inkscape, GIMP, MLT,
Krita and LibreOffice were watched on a display while they ran: none showed a window. The install
locations for Windows and macOS, and for Unreal Engine, Unity, DaVinci Resolve, Godot and OBS on
every system, come from each app's documentation or from memory and were not checked on a real
install. If an app of yours is installed somewhere else, add your own adapter for it with a
different id.

### Apps that only work with their window open

There is no adapter for these, because none could do what an adapter promises:

| App | Why | What to use instead |
| --- | --- | --- |
| Photoshop | Its scripts and actions run inside the open app. | ImageMagick or GIMP. Krita opens many PSD files. |
| Illustrator | Its scripts run inside the open app. | Inkscape, with SVG or PDF files. |
| Premiere Pro | Its scripts and exports run inside the open app or Media Encoder. | ffmpeg, or MLT with a Kdenlive or Shotcut project. |

An AI can still write a script for one of them. You then run it yourself, from the app's own Scripts
menu.

## Your own adapters

Put one JSON file for each app in the `app-harness` folder inside Consilium's data folder:

| Platform | Adapters folder |
| --- | --- |
| Windows | `%APPDATA%\io.github.ag3nt47.consilium\app-harness` |
| macOS | `~/Library/Application Support/io.github.ag3nt47.consilium/app-harness` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/io.github.ag3nt47.consilium/app-harness` |

**Open the adapters folder** in Settings opens it (and makes it if it is not there). The file's
name must be the adapter's `id` followed by `.json`. Press **Refresh** after adding or changing a
file; restarting is not needed.

### A complete example

This is [`examples/app-harness/graphviz.json`](../examples/app-harness/graphviz.json), saved as
`graphviz.json`:

```json
{
  "schema_version": 1,
  "id": "graphviz",
  "name": "Graphviz",
  "door": "command-line",
  "find": {
    "windows": {
      "names": ["dot"],
      "locations": ["%ProgramFiles%\\Graphviz\\bin\\dot.exe"]
    },
    "macos": {
      "names": ["dot"],
      "locations": ["/opt/homebrew/bin/dot", "/usr/local/bin/dot"]
    },
    "linux": {
      "names": ["dot"],
      "locations": ["/usr/bin/dot"]
    }
  },
  "version": { "args": ["-V"] },
  "can": [
    "draw a diagram from a text description",
    "lay out boxes and arrows by itself"
  ],
  "hand_over": {
    "args": ["-Tsvg", "{input}", "-o", "{output}"],
    "script": "{input} is a .dot text file and {output} the drawing; -Tpng or -Tpdf in place of -Tsvg picks another format"
  },
  "result": "The file named as {output}. Mistakes in the text are in the command output with their line number.",
  "cautions": [
    "A drawing replaces a file that already has the output's name.",
    "A diagram with thousands of boxes can take minutes."
  ]
}
```

With Graphviz installed, the AIs are told its command form as
`/usr/bin/dot -Tsvg {input} -o {output}` (with the path found on your computer), and that it is
your own adapter.

An adapter of yours that has the id of a built-in one is refused. If you saved `inkscape.json` from
an earlier version of this page, delete it: Inkscape is built in now.

### Fields

Every field below is checked. A field that is not in this table is refused, so a misspelt field is
never silently dropped.

| Field | Required | Rules |
| --- | --- | --- |
| `schema_version` | yes | `1`. |
| `id` | yes | Lowercase letters, digits and interior hyphens, up to 32 characters. The same as the file name without `.json`. Not the id of a built-in adapter. |
| `name` | yes | The app's name, up to 40 characters. |
| `door` | yes | `scripting`, `command-line` or `remote-control`. |
| `find` | yes | Where to look, for `windows`, `macos` and `linux`. At least one system needs a name or a location. |
| `find.<system>.names` | no | Up to 6 program names to look up on the search path. A bare file name of letters, digits and `. _ + -`: never a path, never a command. On Windows `.exe`, `.cmd` and `.bat` are added for you. |
| `find.<system>.locations` | no | Up to 8 whole paths to the program, each up to 260 characters. See below. |
| `version.args` | no | Up to 4 arguments that make the program print its version. No placeholders. For your own adapters this is shown to you and never run. |
| `can` | yes | 1 to 8 short phrases, each up to 80 characters. |
| `hand_over.args` | yes | The arguments that follow the program, one list entry for each argument: up to 24, each up to 120 characters, 400 in all. Empty for `remote-control`, and only for it. |
| `hand_over.script` | yes | What the script is and what each placeholder stands for, up to 200 characters. |
| `result` | yes | How the result comes back, up to 240 characters. |
| `windowed_on_windows` | no | `true` when the Windows program is a windowed one, such as `Unity.exe`. PowerShell does not wait for those, so the command form is given an ending that does. |
| `cautions` | no | Up to 6 things to know before approving, each up to 200 characters. |
| `unverified` | no | Leave it out when the command form is certain. Otherwise say which part is not, up to 300 characters; it is shown wherever the adapter is shown. |

All text must be plain printable text on one line: no control characters, no line breaks and no
invisible characters that hide or reorder text.

### The command form

`hand_over.args` is a list, never one string, so an argument is always one argument. The fixed
text of an argument may hold only letters, digits and `- _ = . , : / + @ [ ]`: no spaces, quotes or
shell marks. Three placeholders stand for paths, and nothing else in braces is accepted:

| Placeholder | Stands for |
| --- | --- |
| `{script}` | The script file the AI wrote. |
| `{input}` | A file or folder the app reads (a video, a drawing, a project). |
| `{output}` | The file the app writes. |

A placeholder can be a whole argument (`{script}`) or part of one (`-script={script}`).

### Locations

A location is the whole path to the program, written the way its system writes paths:

- **macOS and Linux**: starts with `/` or with `~/` for your home folder, with `/` between
  folders.
- **Windows**: starts with a drive such as `C:\`, or with `%ProgramFiles%\`,
  `%ProgramFiles(x86)%\` or `%LocalAppData%\`, with `\` between folders (written `\\` in JSON). No
  other variable is filled in.

One `*` is allowed, for the part of a folder or file name that changes with the version, as in
`%ProgramFiles%\\Blender Foundation\\Blender *\\blender.exe`. When several folders fit, the newest
version with the program in it is the one found, and what the `*` stood for is shown as the
version. `.` and `..` are not allowed, nor are quotes, `` ` ``, `$`, `;`, `|`, `&`, `<` or `>`.

### When a file is refused

A file that breaks a rule is listed under **Refused adapter files** with the reason, and is never
shown to an AI. The other adapters are not affected. A file is refused when it:

- is not a regular file, is larger than 16 KiB, or is not UTF-8 text;
- is not valid JSON, lacks a required field, or has a field that is not in the table;
- has a `schema_version` other than `1`, an `id` that differs from the file name, or the id of a
  built-in adapter;
- has text that is too long, empty, or not plain printable text;
- names a program that is not a bare file name, or a location that breaks the rules above;
- uses a placeholder other than `{script}`, `{input}` and `{output}`, or an argument with a
  character outside the allowed set;
- is a `remote-control` adapter with arguments, or any other adapter with none;
- is the 33rd or a later adapter: 32 of your own are read.

## What the AIs are told

An AI is told about the apps only when at least one was found, and only when it has a project
folder to write a script into and a way to change files there (its own tools, or command boxes
that run in that folder). A local model with a short prompt is told about an app when the request
names it. The text is never longer than 2,000 characters; with three apps it stays under 1,200.
Every app gets its name and command form first, on a line such as
``- FreeCAD 1.0.2: `/usr/bin/freecadcmd {script}` ``. Details (what the placeholders stand for, what
the app can do, its first caution) are then added in the order of the table above, until the text is
1,600 characters long. Apps that do not fit in the 2,000 are named in a closing note and stay listed
in Settings.

For a computer with only ffmpeg it reads:

```text
Apps on this computer you can drive:
- ffmpeg 6.1.1 (command line): convert and compress media; cut, join and resize; pull out frames or sound. `/usr/local/bin/ffmpeg -hide_banner -nostdin -n -i {input} {output}`; no script: an option goes before the path it applies to. Caution: A long encode can use every processor core.
To drive one, even with tools of your own: write the script to a file in the project folder, show it, say where the result will be written, and run the form in a command box with real paths for the {placeholders}; the person approves it like any command. A box stops after 10 minutes. An app not listed is not installed.
```

Each app's full line carries its marks: `untested` for a command form that was not run when the adapter
was written, `command line untested` for Blender, `unverified arguments: check its help first`
for an adapter marked `unverified`, and `the person's own adapter` for one of yours. A short line
says `untested`, `unverified` or `own adapter`. Settings shows the exact text under **What the AIs
are told**.
