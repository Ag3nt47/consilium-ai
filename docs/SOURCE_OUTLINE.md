# Preview a declaration change

Go to **Settings → Tools and terminal → Offline skills → Source outline**. Choose a UTF-8 JavaScript or TypeScript file up to 1 MiB. Leave the function scope empty and select **Build outline**.

1. Open **Preview one declaration replacement**. Enter an exact name from the outline, including its class or namespace when present. For example, use `Widget.draw` for a method.
2. Choose **Read declaration**. Edit only the text shown in **Replacement**. A variable may show just `count = 1` because the surrounding `const` and semicolon belong to the statement.
3. Choose **Preview replacement** and review it alongside the original.
4. Choose **Download edited copy** for a separate UTF-8 text file, such as `edited-widget.ts.txt`. The `.txt` ending lets you review scripts as text. If downloads are unavailable, **Copy edited file** puts the edited source on the clipboard.

Both actions include the entire file, even private text outside the preview. **Copy outline** copies just the list of symbols.

The original file stays untouched. Consilium runs no source code and sends nothing to an AI. The clipboard can contain private information and may sync to your other devices.

## What the check covers

- The selected declaration and the replacement must each fit within 64 KiB. The edited file must fit within 1 MiB.
- The name must identify exactly one supported declaration. Anonymous declarations, computed member names, destructured bindings and ambiguous names such as overloads are unavailable.
- The worker parses the whole proposed file and checks that the replacement occupies exactly one declaration of the same kind. It preserves the names and kinds of nested declarations. It does not check project types, imports or behavior. Run your project's tests before using the change.
- The worker rereads the selected file before preview and again before copying or downloading. A changed or unreadable file blocks the action. Some browsers retain a snapshot of a selected file. If you edit it elsewhere, select it again and rebuild the outline.
- Selecting a revised file with the same name can reuse the previous syntax tree. A preview leaves that tree unchanged. Selecting a new file or changing the declaration invalidates the preview.

Other supported languages still have their outline view. The separate command-line editor in `scripts/symbol-edit.mjs` can write to disk.

## Command-line file limits

The command-line outline and editor require valid UTF-8. The editor checks the original file, the replacement from `--with <file>` or `--with -` (standard input), and the resulting file against a 1 MiB limit each. It counts replacement bytes before trimming and checks the edited size after restoring line endings. An invalid byte anywhere in the source blocks the edit, even outside the chosen declaration. Convert the file to UTF-8 and read the declaration again to get a fresh mark.

## Markdown section boundaries

For Markdown and MDX, the outline and command-line editor ignore headings inside backtick or tilde fences. A closing line needs the same marker repeated at least as many times as on the opening line, with up to three leading spaces and only spaces or tabs after the markers. A line with a language label inside the example leaves the fence open.

An unclosed fence hides headings through the end of the file. Before replacing a section, run `node scripts/symbol-edit.mjs guide.md "Section name"` and check the printed range and text. The outline uses a line-based scan and can miss Markdown nested in lists or block quotes.

## What loads when you open a file

Outlines for languages such as Python use the text parser. A JavaScript or TypeScript outline loads the bundled compiler on first use. Only type checks load the bundled declaration library. These files ship with the app and need no internet connection.

To check downloads with a temporary source file and a fresh Chromium profile, run `node scripts/check-outline-download.mjs` with Playwright installed.

After `npm run build`, run `node scripts/check-outline-worker.mjs` with Playwright and Chromium. The check serves the built assets on loopback, opens a Python and a JavaScript file, then checks a TypeScript error and its correction. It counts uncompressed JavaScript bytes requested by the worker, including the entry point.

| Step | Cumulative bytes in the measured build |
|---|---:|
| Python outline | 23,645 |
| JavaScript outline | 3,527,091 |
| TypeScript diagnostics | 5,916,923 |
| Corrected TypeScript draft | 5,916,923 |

The previous worker loaded 5,916,574 bytes on its first request. Total installed size is essentially unchanged. Run `node scripts/check-deferred-panels.mjs` to exercise the search, local AI, process and update panels and confirm that they load after first use.
