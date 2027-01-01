# Offline TypeScript feedback

## Check drafts in Settings

Open **Settings → Tools → Offline skills → JavaScript and TypeScript diagnostics**. Choose up to 16 JavaScript or TypeScript files from one folder, up to 1 MiB combined. Include sibling files that supply imports. Each file opens as an editable draft in memory. The checker never runs your code or saves your changes to disk.

- Choose **Check files** for one check. Select an issue to open its draft and highlight the affected text. **Copy diagnostics** copies the report.
- Turn on **Check as I type** to check the selection immediately and again after a 600 ms pause in typing. A change in one file can affect another, so each pass checks all selected drafts. You can keep typing during a check. The previous report disappears on the first edit and only the latest result appears.
- Uncheck the option, choose **Cancel** or collapse the panel to stop live checks. **Clear drafts** also removes the selected text. Live checks start off whenever you reopen the panel.

The local worker uses bundled browser types, ignores project configuration and stops a check after 30 seconds. It shows up to 40 issues. Its parser is released after 90 seconds of inactivity. Unselected imports can appear as missing.

## Run the command-line helper

Open **Settings → Tools → Offline skills** and expand **Find JavaScript and TypeScript errors separately from IDE hints**. The skill ID is `typescript-feedback`. Run the helper on demand from a trusted Consilium checkout with its development dependencies installed.

```sh
node scripts/language-feedback.mjs src/deliver.mjs
node scripts/language-feedback.mjs --json src/quick-prompt.d.mts
```

For another source folder, change to that folder and invoke the helper by its absolute path in your trusted checkout. Name the files you want to check together, including imported files that supply types. Paths must stay under the current directory and cannot pass through symbolic links.

The helper uses the TypeScript language service installed with Consilium. It checks syntax and types in JavaScript, JSX, TypeScript and TSX, including files with module extensions. A report gives the file, one-based line and column, TypeScript code, diagnostic kind and message. In JSON mode, read `errors` first. The `hints` list includes editor suggestions such as an unused local. A hint alone leaves the check successful.

| Exit | Meaning |
|---|---|
| 0 | No errors in this selection |
| 1 | Syntax or semantic errors |
| 2 | Invalid selection or incomplete check |

### Command-line scope and limits

The check uses strict ES2021 settings, standard library types, bundler-style imports and JavaScript checking. It uses only the files named and the compiler’s bundled libraries. It does not run the selected code, install dependencies, load project plugins, read a project configuration or start a persistent server. It checks both application code and explicitly selected declaration files.

Select up to 16 files, each at most 1 MiB and together at most 2 MiB. A worker has a 45-second deadline and a 256 MiB old-generation heap limit. Each group shows up to 24 diagnostics with messages of at most 300 characters. The JSON report counts additional entries in `omitted`.

An import can be unresolved because its source or ambient types were left out. Project aliases and compiler settings may also differ. Use the project's own type check in a trusted workspace for the final result.
