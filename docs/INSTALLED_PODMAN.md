# Installed rootless Podman check

[Run the installed package check](../.github/workflows/installed-podman.yml)
on a disposable Ubuntu 22.04 x86-64 runner. The workflow verifies the SHA-256
of the published 0.6.26 DEB before installation and checks the installed
version. It starts the runner's user manager so Podman can use cgroup v2.
Only package installation and starting that manager need administrator access.

To repeat the test with those prerequisites in place, run this command as the
unprivileged runner from the checkout.

```sh
env -i PATH=/usr/bin:/bin /bin/bash scripts/check-installed-podman.sh
```

The CLI uses a temporary home, an empty council and a disposable project.
The checker compares the emitted Bash script with Git blob
`fad84f5194056a861f03a556ddc3690954297e8b` at v0.6.26. It builds a
private Podman image from the local static BusyBox executable. Docker is
absent from the tool's search path. The check requires a real rootless
engine, a private image store and a running guest with the expected image.

Keep the workflow commit, installer digest, executable and script digests,
Podman version, image ID and successful job link. The guest must answer a
fresh challenge in the writable project, see only loopback and no IPv4
routes, have no effective, permitted or bounding capabilities, and report
no-new-privileges. Its cgroup limits must be 512 processes and 4 GiB.
The host checks the sole project mount, a protected sibling file, missing
image refusal, success and exit 23, and removal of the fixture containers
and image.

The trial covers the emitted Linux tool for the pinned release. It cannot
verify later source revisions, a disappearing image after inspection, the
desktop command box, Windows containers or a local model selecting a tool.
Use only synthetic project files. Review the installer digest and emitted
blob together before updating the release pin.
