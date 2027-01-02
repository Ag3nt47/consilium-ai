# Isolation

Settings, Access, or the tile **Isolation** in the Control Room. Two switches, both off by default.

## Run command boxes behind a wall

Each command box runs in the strongest kind that works on this computer:

1. **Virtual machine**: a system kernel of its own for the one command (`virtme-ng` with QEMU and
   KVM), or a container program that starts one (Kata).
2. **Container**: Docker or Podman, without network and rights, with only the project folder inside.
   Needs an image you choose. Consilium downloads none.
3. **System sandbox**: bubblewrap on Linux, `sandbox-exec` on macOS. The command reads this
   computer, except the usual places for keys and sign-ins, and writes only the project folder.
4. **Throwaway copy**: a Git worktree. The project is safe; the rest of the computer is not. What
   changed waits in the panel until you bring it in or throw it away. Files that Git ignores, such as
   installed packages or `.env`, are not in the copy, and new ones are not kept.

A kind counts only after a test on this computer: a command must have run and must have failed to
write outside or read Consilium's own files. The result of each box names the kind that was used. You set the weakest kind you
accept. When nothing as strong works, the box does not run and the chat says why.

A box that installs software or needs administrator rights cannot work in there. Clicking Run then
shows you the box again and says that it runs outside. Auto-run never starts one.

The Git hooks and settings of the project, and of the repositories directly in it, cannot be changed
or moved away from behind a wall, because Git would obey them later, outside. The project's other
files can: a changed build script does what it says when you run it yourself.

## Keep the AIs' own programs in the project folder

An AI that may change files starts behind the system sandbox, also as a worker or a specialist. Its program and all it starts can
write only the project folder, the program's own settings, the tools' caches and the temporary
folder. The programs in `~/.cargo/bin`, `~/.bun/bin` and `~/go/bin` stay as they are. It limits writing. The AI can still read your files and use the network, which it needs.

## What each system has

- Linux: all four, as far as they are installed.
- macOS: container, `sandbox-exec` and copy (written for it, not yet tried on a Mac). No virtual machine for single commands.
- Windows: only the copy. No sandbox for the AIs' own programs: with that switch on, their turns do
  not start there and the message says why.

An emulated virtual machine (without KVM) can be allowed. Each command then waits half a minute or
more.

Code: `src-tauri/src/isolation/`, `src/features/isolation/`. Demo: `?isolation=1`. To test the walls
of a Linux computer by hand:
`CONSILIUM_TEST_IMAGE=<local image> cargo test --locked --lib every_wall -- --ignored --nocapture`.

## Checking macOS command boxes

Run this from `src-tauri` on a Mac with `/usr/bin/sandbox-exec` and `/usr/bin/nc`.

```sh
cargo test --locked --lib isolation::tests::macos_command_box_enforces_file_and_network_settings -- --exact --ignored --nocapture
```

The macOS CI step requires a receipt from the native sandbox. It fails if the sandbox is
unavailable or the test name selects no tests. A disposable Git project and an empty Council
profile hold the fixtures. The test writes inside the project, checks that a sibling and a
Git hook stay unchanged and tries to read a synthetic profile file through a project link.
A listener on 127.0.0.1 checks the same command with networking enabled, disabled and enabled
again. Each run must return exit 7. This exercises the native command box from source.
Installed desktop acceptance, AI turns and container engines need separate checks.
