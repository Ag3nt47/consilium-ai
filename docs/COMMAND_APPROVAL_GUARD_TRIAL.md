# Install and administrator approval checks

Codex replayed all 27 classifier examples from [PR #747](https://github.com/Ag3nt47/consilium-ai/pull/747)
at `df39cded` against the 0.6.25 candidate. The test supplied strings to Rust functions.
No fixture was sent to a shell, installer, network client or privilege prompt.

| Classifier | Examples | Before this change | After |
|---|---:|---|---|
| Software installation | 20 | 2 unnecessary approvals, 1 missed approval | 20 matched |
| Administrator rights | 7 | 1 unnecessary approval, 4 missed approvals | 7 matched |

The changes in [agents.rs](../src-tauri/src/agents.rs) and
[toolbox.rs](../src-tauri/src/toolbox.rs) reuse the existing check for inert here-documents.
The classifiers keep quoted data together and inspect nested shell commands separately.
Exceeding the eight-level nesting limit requires approval. The destructive-command
scanner, dedicated command judge, command-box checks and grant consumption are unchanged.

## Verification and limits

All 15 focused tests passed with Rust 1.101.0 on Linux. They included six existing
classifier tests, two project virtual-environment tests, four destructive-command
tests and three new tests. The 27 examples above are included in that coverage.
Additional inputs covered redirection, nested substitutions, missing end markers,
multiline data, Unicode and excessive nesting.

The isolated test binary compiled the affected source functions and test bodies
with `rustc --test`. It used a process ID in place of a UUID for disposable test
directory names. Both edited source files parsed with rustfmt. The check did not
build Tauri, run a provider or exercise a native approval dialog. Static command
classification cannot determine everything an arbitrary program will do.

For the full native test suite, run `cargo test --locked --lib` from `src-tauri` on
a configured build host. The historical cases are in
`elevation_guard_recognises_native_admin_paths_without_blocking_plain_shells` and
`install_guard_ignores_heredoc_and_quoted_script_data_but_catches_shell_installs`.
