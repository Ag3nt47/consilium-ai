# Consilium modules

Modules are optional local workflows that appear behind the **Modules** button. They extend what a
council can do without becoming part of the Consilium binary.

The first module format is deliberately small and safe:

- Consilium reads a local `module.json` manifest. It does not download module code.
- An action supplies a workflow prompt and may request one or more input files.
- Pressing **Run** sends that prompt and the selected files into the open conversation.
- The active council, access level, command approvals, install approvals, and administrator rules
  remain in force. A module has no direct process runner and no way around those controls.

## Install a module

Create one folder per module under Consilium's data directory:

| Platform | Modules directory |
| --- | --- |
| Windows | `%APPDATA%\io.github.ag3nt47.consilium\modules` |
| macOS | `~/Library/Application Support/io.github.ag3nt47.consilium/modules` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/io.github.ag3nt47.consilium/modules` |

The folder name must equal the manifest's lowercase `id`. For example:

```text
modules/
└── release-readiness/
    └── module.json
```

Restarting is not required. Open **Modules** again to refresh the installed catalog.

## Manifest

The supported schema is [module.schema.json](module.schema.json). A minimal module looks like this:

```json
{
  "schema_version": 1,
  "id": "release-readiness",
  "name": "Release Readiness",
  "version": "0.1.0",
  "description": "Turn release evidence into a council-reviewed go/no-go checklist.",
  "actions": [
    {
      "id": "review",
      "name": "Review a release",
      "description": "Attach notes or build evidence and ask the council for a decision.",
      "prompt": "Review the attached release material. Produce a concise go/no-go checklist, cite every blocker, and assign each unresolved item.",
      "files": {
        "required": true,
        "multiple": true,
        "extensions": ["md", "txt", "json", "log"]
      }
    }
  ]
}
```

Rules enforced by the app:

- Module and action ids are lowercase letters, digits, and interior hyphens, up to 64 bytes.
- A manifest is at most 64 KiB and contains up to 16 actions and up to 8 renderers, with at least one action or renderer.
- Each prompt is at most 16 KiB.
- File extensions are lowercase ASCII after normalization and omit the leading dot.
- Unknown manifest fields are rejected so misspellings do not silently weaken an action.
- A broken module is reported in the menu but does not hide other installed modules.

### Project Workspace renderers

Optional renderer entries declare an `id`, `name`, `format: "sandboxed-html"`, file `extensions`, and a self-contained HTML `document` of up to 48 KiB. The document can listen for the `consilium-workspace-render` message and read its `file` metadata and `bytes` ArrayBuffer. The app serves the document once from a dedicated workspace-protocol route with a restrictive document CSP, mounts it in a script-only, opaque-origin sandbox, and sends the open file once following a verified document handshake. A renderer runs only after native subframe navigation isolation has attached. The Windows WebView2 guard supports this boundary. macOS and Linux withhold module previews and file delivery until their equivalent native guard is available. Built-in Markdown, Mermaid, STL and glTF previews are independent of this optional renderer path.

The Project Workspace Share action queues a bounded read-only copy of the open file and its project-local references for connected computers sharing the conversation. Rejected or incomplete transfers are discarded and may be shared again explicitly. The receiving copy never modifies the receiver's project folder.

### Built-in connector adapters

A manifest may select a built-in read-only connector with a `connector` object. The supported schema-v1
adapters are `angerona`, `angerona-mini-scanner`, `jarvis`, and `optimus`. Consilium, not the manifest, owns their bounded installation and
process detection. A manifest cannot supply an executable, arguments, environment, shell command, or
update URL.

Connector status appears above that module's actions. Actions are still ordinary prompts sent to the
council: opening, safe stopping, reviewing updates, or continuing saved-approved updates uses the same
permissions and exact approval gates as any other message. Detection is evidence, not authority to install
software or broaden the application's saved scope.

Consilium includes the Angerona Mini Scanner card in Modules. It shows local Windows status and opens the
official GitHub releases page. To make the Windows portable release detectable, save the
[official v1.1.3 x64 EXE](https://github.com/Ag3nt47/Angerona-Mini-Scanner/releases/tag/mini-scanner-v1.1.3)
as `%LOCALAPPDATA%\Consilium\tools\angerona-mini-scanner\Angerona-Mini-Scanner-windows-x64.exe`.
Consilium verifies the checksum before reporting the file as ready. On other platforms, the card links to GitHub.

The built-in Optimus card reports the detected installation and running state, and links to the
official GitHub releases. Its module ID is `optimus-status`. Installed optional Optimus modules
keep their existing `optimus` ID and workflows.

The repository includes five copy-ready examples:

- [`examples/modules/release-readiness/module.json`](../examples/modules/release-readiness/module.json)
  reviews release evidence.
- [`examples/modules/athena/module.json`](../examples/modules/athena/module.json) reviews Athena Game
  Harness plans, practice evidence, candidate lessons, and Windows preflight evidence. It intentionally has
  no launch or input-control action while Athena's standalone runtime is not available. Its boundaries are
  mapped to the source plan in the [Athena requirements audit](athena-module-requirements.md).
- [`examples/modules/angerona/module.json`](../examples/modules/angerona/module.json) detects a supported
  Angerona installation and provides council workflows for status, open, safe stop, and read-only update
  review. Angerona's own STOP, package custody, rollback, and activation safeguards remain authoritative.
- [`examples/modules/jarvis/module.json`](../examples/modules/jarvis/module.json) detects an existing
  JARVIS Local installation and provides council workflows for status, open, safe stop, and read-only update
  review. JARVIS retains its own local-only binding, action approval queue, and shutdown cleanup.
- [`examples/modules/optimus/module.json`](../examples/modules/optimus/module.json) detects an existing
  Optimus installation and provides council workflows for status, open, safe stop, and only the app/driver
  updates already approved inside Optimus. It does not install Optimus or run cleanup/debloat.

## Signed module packages and distribution

Modules can be distributed and installed in the UI using signed `.consilium-module.json` packages:

- A package wraps an exact UTF-8 `module.json` string, its lowercase hex `manifest_sha256`, `publisher_id`, `key_id`, `algorithm` (`ed25519-sha256`), and a base64 Ed25519 signature over `consilium-module-package-v1\n<publisher_id>\n<key_id>\n<manifest_sha256>`.
- Trusted Ed25519 publisher keys are stored locally in `<modules>/trusted-publishers.json` and managed inside **Modules → Trusted publishers**.
- **Modules → Install package…** (and **Update…** on each module card) inspects the package, verifies its SHA-256 digest, schema v1 rules, strict SemVer version, and Ed25519 signature against Trusted Publishers, binds the package and existing target state to that inspection, rejects installed manifest/package-metadata mismatches, blocks downgrades and cross-publisher overwrites, and stages updates atomically.
- **Remove** removes an installed module directory after explicit confirmation.

Use `scripts/module-package.mjs` to generate publisher keys, sign packages, and verify packages cross-platform:

```text
node scripts/module-package.mjs keygen --publisher <publisher-id> --key <key-id> --out-dir <dir>
node scripts/module-package.mjs sign --manifest module.json --private-key <key.pem> --publisher <publisher-id> --key <key-id> --out <id>.consilium-module.json
node scripts/module-package.mjs verify --package <id>.consilium-module.json --public-key <base64-or-hex>
```

## What comes next

Schema version 1 now supports prompt-and-files workflows, bounded read-only status adapters, and Ed25519-signed distribution packages with install/update/remove controls. Future versions can add richer forms, structured results, and module-specific views without granting manifests arbitrary command execution. Those additions should remain explicit capabilities, versioned in the schema.
