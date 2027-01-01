# Offline TypeScript feedback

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

## Scope and limits

The check uses strict ES2021 settings, standard library types, bundler-style imports and JavaScript checking. It uses only the files named and the compiler’s bundled libraries. It does not run the selected code, install dependencies, load project plugins, read a project configuration or start a persistent server. It checks both application code and explicitly selected declaration files.

Select up to 16 files, each at most 1 MiB and together at most 2 MiB. A worker has a 45-second deadline and a 256 MiB old-generation heap limit. Each group shows up to 24 diagnostics with messages of at most 300 characters. The JSON report counts additional entries in `omitted`.

An import can be unresolved because its source or ambient types were left out. Project aliases and compiler settings may also differ. Use the project's own type check in a trusted workspace for the final result.
