# Running the installed Linux sandbox check

The [Linux acceptance job](../.github/workflows/installed-sandbox.yml) exercises
the Bash `sandbox-run` emitted by the published 0.6.25 DEB. The
[general installed skill suite](INSTALLED_SKILL_CHECKS.md) still uses a
stand-in container engine. Keep the two results separate.

[Job 164888660108](https://github.com/Ag3nt47/consilium-ai/actions/runs/53244948578/job/164888660108)
at `c898773b7490b60252b19122a4caf1e05af53e42` passed with Docker 28.0.4
and the installed 0.6.25 tool (SHA-256
`08ef75bd36c508a6975ebc593cdc9b7d927c0e73666eb1f8ae76ea658c9cc846`).
That version checked for a local image before launch. The later source changes
also forbid pulls at launch and reject an invalid `--image` before contacting an
engine. Those changes still need a new installer trial.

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

## Check the source separately

Run `node --test tests/sandbox-run.test.mjs` to check argument handling with
stand-in executables on Windows PowerShell 5.1 or Bash. They record the actual
arguments and return 125 on launch after a successful inspection. The tests
require `--pull=never` even if the person selected `--net`.

On the same disposable Linux runner, repeat the Docker check against the
checkout with its own temporary image and project.

```sh
env -i PATH=/usr/bin:/bin /bin/bash scripts/check-installed-sandbox.sh --source
```

This mode skips the installed CLI. Its log and script digest cover the checkout
only. The workflow runs the installed check and this source check separately.

## Read the result

Keep the workflow commit, DEB digest, executable and script digests, local
image ID and Docker version with the run. Require a successful job including
cleanup. The script checks all of the following.

- A missing image returns 3 and leaves no command marker.
- A command reads a fresh challenge from a writable project with a space in its
  name. It checks for loopback alone, zero effective and bounding capabilities,
  `NoNewPrivs=1` and no Docker socket before writing a response. The updated
  checker also requires zero permitted capabilities and an empty IPv4 route table.
- While that command is running, the host checks the exact image, sole project
  bind mount, disabled network, 512-process limit, 4 GiB limit and auto-removal.
- Successful and failing commands return 0 and 23 respectively. The script checks
  the tool's summaries and verifies there are no remaining fixture containers.

A pass on the installed script covers this Linux Docker path for the pinned release.
Real Podman and Windows containers, desktop command approval and a model
choosing the tool remain separate trials.
The mounted project is deliberately writable. Use only synthetic files.

For a new release, review the DEB digest in the workflow and the emitted
`sandbox-run.sh` blob in the checker together before updating the pins.
