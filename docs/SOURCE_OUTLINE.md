# Preview a declaration change

Go to **Settings → Tools and terminal → Offline skills → Source outline**. Choose a UTF-8 JavaScript or TypeScript file up to 1 MiB. Leave the function scope empty and select **Build outline**.

1. Open **Preview one declaration replacement**. Enter an exact name from the outline, including its class or namespace when present. For example, use `Widget.draw` for a method.
2. Choose **Read declaration**. Edit only the text shown in **Replacement**. A variable may show just `count = 1` because the surrounding `const` and semicolon belong to the statement.
3. Choose **Preview replacement** and review it alongside the original. **Copy edited file** places the entire edited source on the clipboard, including text outside the preview. **Copy outline** copies just the list of symbols.

The original file stays untouched. Consilium runs no source code and sends nothing to an AI. The clipboard can contain private information and may sync to your other devices.

## What the check covers

- The selected declaration and the replacement must each fit within 64 KiB. The edited file must fit within 1 MiB.
- The name must identify exactly one supported declaration. Anonymous declarations, computed member names, destructured bindings and ambiguous names such as overloads are unavailable.
- The worker parses the whole proposed file and checks that the replacement occupies exactly one declaration of the same kind. It preserves the names and kinds of nested declarations. It does not check project types, imports or behavior. Run your project's tests before using the change.
- The worker rereads the selected file before preview and again before copying. A changed or unreadable file blocks the action. Some browsers retain a snapshot of a selected file. If you edit it elsewhere, select it again and rebuild the outline.
- Selecting a revised file with the same name can reuse the previous syntax tree. A preview leaves that tree unchanged. Selecting a new file or changing the declaration invalidates the preview.

Other supported languages still have their outline view. The separate command-line editor in `scripts/symbol-edit.mjs` can write to disk.
