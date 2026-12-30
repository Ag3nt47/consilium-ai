# Isolation

Settings, Access, or the tile **Isolation** in the Control Room. Two switches, both off by default.

## Run command boxes behind a wall

Each command box runs in the strongest kind that works on this computer:

1. **Virtual machine**: a system kernel of its own for the one command (`virtme-ng` with QEMU and
   KVM), or a container program that starts one (Kata).
2. **Container**: Docker or Podman, without network and rights, with only the project folder inside.
   Needs an image you choose. Consilium downloads none.
3. **System sandbox**: bubblewrap on Linux, `sandbox-exec` on macOS. The command reads this
   computer without your keys and sign-ins, and writes only the project folder.
4. **Throwaway copy**: a Git worktree. The project is safe; the rest of the computer is not. What
   changed waits in the panel until you bring it in or throw it away.

A kind counts only after a test on this computer: a command must have run and must have failed to
write outside. The result of each box names the kind that was used. You set the weakest kind you
accept. When nothing as strong works, the box does not run and the chat says why.

A box that installs software or needs administrator rights cannot work in there. It runs outside,
after you approve that exact box.

## Keep the AIs' own programs in the project folder

An AI that may change files starts behind the system sandbox. Its program and all it starts can
write only the project folder, the program's own settings, the tools' caches and the temporary
folder. It limits writing. The AI can still read your files and use the network, which it needs.

## What each system has

- Linux: all four, as far as they are installed.
- macOS: container, `sandbox-exec` and copy. No virtual machine for single commands.
- Windows: container (with a Linux image) and copy. No sandbox for the AIs' own programs.

An emulated virtual machine (without KVM) can be allowed. Each command then waits half a minute or
more.

Code: `src-tauri/src/isolation/`, `src/features/isolation/`. Demo: `?isolation=1`. To test the walls
of a Linux computer by hand:
`CONSILIUM_TEST_IMAGE=<local image> cargo test --locked --lib every_wall -- --ignored --nocapture`.
