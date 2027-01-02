# Running the installed Linux sandbox check

The [Linux acceptance job](../.github/workflows/installed-sandbox.yml) exercises
the Bash `sandbox-run` emitted by the published 0.6.25 DEB. The
[general installed skill suite](INSTALLED_SKILL_CHECKS.md) still uses a
stand-in container engine. Keep the two results separate.

## Repeat on a disposable machine

Use an x86-64 Ubuntu 22.04 runner with a local Docker daemon. The test account
needs access to its Unix socket. Use a dedicated runner because Docker access
allows changes to the host. The job downloads the public installer, checks its
SHA-256 before installation and obtains `busybox-static` and `jq` from Ubuntu.
With those prerequisites installed, run the following from the checkout.

```sh
env -i PATH=/usr/bin:/bin /bin/bash scripts/check-installed-sandbox.sh
```

The check starts the installed CLI in a fresh home with an empty council and
automatic updates disabled. It checks the emitted tool against the Git blob at
the release tag, then imports a temporary image made from the local static
BusyBox executable. The image uses the test account's numeric UID and GID.
No registry image, model or cloud account is needed.

## Read the result

Keep the workflow commit, DEB digest, executable and script digests, local
image ID and Docker version with the run. Require a successful job including
cleanup. The script checks all of the following.

- A missing image returns 3 and leaves no command marker.
- A command reads a fresh challenge from a writable project with a space in its
  name. It checks for loopback alone, zero effective and bounding capabilities,
  `NoNewPrivs=1` and no Docker socket before writing a response.
- While that command is running, the host checks the exact image, sole project
  bind mount, disabled network, 512-process limit, 4 GiB limit and auto-removal.
- Successful and failing commands return 0 and 23 respectively. The script checks
  the tool's summaries and verifies there are no remaining fixture containers.

A pass covers this Linux Docker path for the pinned release. Podman, PowerShell,
desktop command approval and a model choosing the tool remain separate trials.
The mounted project is deliberately writable. Use only synthetic files.

For a new release, review the DEB digest in the workflow and the emitted
`sandbox-run.sh` blob in the checker together before updating the pins.
