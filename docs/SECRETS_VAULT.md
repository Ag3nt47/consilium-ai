# Secrets vault

Keys and passwords, encrypted on this computer. Off until you turn on **Keep secrets in an
encrypted vault** (Control Room → Secrets vault, or Settings → AI permissions).

## What it does

- `vault.json` in Consilium's data folder holds each secret sealed on its own with
  ChaCha20-Poly1305. Its name, kind, note and vault are authenticated with it, so a sealed value
  cannot be moved to another name or another vault.
- One random key opens them all. Your system's credential store keeps it: Keychain on macOS,
  Credential Manager on Windows, the Secret Service on Linux (GNOME Keyring, KWallet, KeePassXC).
- Where there is no such store, or you prefer it, a passphrase wraps the key (PBKDF2-HMAC-SHA256,
  600,000 rounds). It is asked for after each start of Consilium and never saved. Nobody can
  recover it.
- If the vault does not open, it is locked. Nothing falls back to plain text.

A value never goes to the window, a log, a prompt or a linked computer. A value that was opened in
this run is masked as `[REDACTED vault secret]` wherever Consilium masks secrets.

## What can be kept in it

| What | How |
|---|---|
| Your own secrets | The form in the panel. The AIs may see the names. |
| The AIs' API keys | **Move them into the vault** takes them out of `api-keys.json`; new keys go straight in. **Move them back out** reverses it. While the vault is locked, those AIs say so instead of answering. |
| Tokens of the phone bridges, keys of the API clients | Put there by those features. |
| A key for an MCP server | Keep it under your own name, and write `vault:Name` as the value of the environment variable. |

## Letting an AI use a secret

With **Let an AI ask to use a secret** on, the AIs learn the names of your secrets. An AI can then
write a `use-secret` box: the secret's name, one environment variable, a shell and one command of a
single line. You see exactly that on a request card. After you approve it, your system's own dialog
shows it again with the folder it runs in. Then it runs once. The output goes back to the AI with
the value masked, and output too long to be checked is not shown at all. Administrator commands are
refused here. With the [command judge](COMMAND_GUARD.md) on, the dialog names first what the command
could destroy. The command runs directly on this computer and not behind the
[isolation](ISOLATION.md) that command boxes get; the dialog says so while that is on.

The command can do anything with the value, also send it away. The switch of the vault has to be on as well. Masking does not find a
value that the command changed first (encoded, reversed). Approve only a command whose destination you know.

## What was tested, and where

- The file format, the passphrase, moving keys in and out, masking and the whole path from an AI's
  box to the masked result: `src-tauri/src/vault/` and `vault_tests.rs`, on every system in CI.
- GNOME Keyring for real, on Linux: `CONSILIUM_TEST_CREDENTIAL_STORE=1 cargo test vault::os`.
- On Windows and macOS the CI step **Verify native credential storage with a disposable test item**
  checks that a unique test item is absent, writes and reads a binary value, replaces it, then
  deletes it and verifies that a second deletion is harmless. Windows uses Credential Manager.
  On macOS the test creates a temporary Keychain, passes its handle to every operation and
  deletes it on exit. The login Keychain stays untouched. The Linux command also runs this
  check locally on a Mac.
