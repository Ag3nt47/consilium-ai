# Approved appointment cards for Aurelia

Consilium can run as a local child process of Aurelia. Start the executable with the single argument `--aurelia-provider-stdio` and use inherited standard input and output pipes. The command exits before normal app startup. It opens no windows, starts no council members and sends no data to model providers.

Aurelia owns the authenticated channel and the human approval step. Do not connect this input to an open port or accept approval records from an untrusted sender. Consilium validates the supplied records. It cannot tell who clicked a button in another app.

## Exchange

1. Read the greeting to get the protocol version and a fresh provider instance ID.
2. After human approval, send one UTF-8 JSON line holding `request`, `decision` and `delivery`. Limit each line to 64 KiB including its newline. Use the current instance for the decision destination, delivery source and delivery destination.
3. For one approved appointment, the result contains a calendar time, a map search string and a contact name. The caller decides how to display those cards. Consilium makes no calendar entry, map request or contact change. A refused exchange returns JSON `null`. A truncated or oversized frame closes the provider.
4. Retry the identical exchange only while valid. The child keeps up to 128 receipt records with identifiers, fingerprints and times. It reconstructs the original card identifiers from that record and takes the appointment fields from the retry. It keeps no copy of the appointment in the receipt. A conflicting delivery cannot reuse a grant.
5. Close the pipe to end the session. Reconnecting requires a new human approval for the new instance. A later denial is not a revocation mechanism for an earlier grant. To discard all outstanding receipts, end the session.

The accepted appointment descriptor is `window-entities` with an approved `READ_WINDOW` scope. The snapshot identifier, revision, content checksum, message chain, grant and deadlines must agree. The original project work is in [#585](https://github.com/Ag3nt47/consilium-ai/pull/585).

## Verification

Run `node scripts/check-aurelia-provider.mjs path/to/consilium` against a local build. The check starts three fresh children with synthetic fixtures. It tests denied and expired decisions, incompatible descriptors, changed content, three cards, repeat delivery, clean shutdown, abrupt provider loss and reconnect with a new approval.

On Linux the isolated provider passed 19 Rust tests and Clippy. Four additional child processes exercised simultaneous sessions, one-second expiry, a refused deadline extension and a new decision after reconnecting. These runs used the provider code in a standalone executable. An installed HUD, a live Council handoff and a matched Windows and macOS trial remain open. The separate [scene interface](AURELIA_SCENES.md) handles AI-written presentations.

The same checker also passed against the [installed Linux 0.6.22 executable](INSTALLED_MODEL_TRIAL.md).
Two real provider processes handled synthetic grants, refused expired and changed
records, returned the three expected cards and closed on EOF. The second process
rejected the first instance's grant. This exercises the packaged Consilium endpoint.
Choosing that provider and handling its loss in the installed Aurelia app remain open.

### Disposable provider-loss trial

On Debian 13 x86-64 with Node 24.24.0, the expanded checker ran against the
previously verified **0.6.22** Linux packaged executable, not a new build.
`consilium --version` reported 0.6.22; its SHA-256 was
`4700e2a2b81e2bff6c156e653b76bec48d8a85510e08929818ec661e49629e98`,
matching [the installed package report](INSTALLED_MODEL_TRIAL.md).
The command used an empty environment except PATH and fresh HOME/XDG directories:

```sh
node scripts/check-aurelia-provider.mjs /path/to/consilium
node --test tests/check-aurelia-provider.test.mjs
```

The first child closed on EOF; the second accepted a new synthetic approval and
was deliberately terminated with SIGKILL (the checker verified the exit signal).
The third had a new instance ID, rejected the lost child's still-unexpired exchange
and the same exchange with only its delivery destination changed, then returned all
three cards for a new grant and an identical retry. It closed on EOF. All three
children wrote zero stderr bytes; the isolated HOME/XDG directories contained no
files afterward. No GUI, model calls, personal profile or paired device took part.

**Probe regression, not a native defect:** with the revised test file and the
unmodified 0.6.25 main checker (`12918e7`), Node reported 7 passed, 3 failed
(exit 1): two sessions rather than three, no interruption requested, and a missing
rejection of a simulated recipient accepting a redirected delivery. Against the
revised checker, the same tests reported 10 passed, 0 failed, 0 skipped (exit 0).
The packaged endpoint passed the expanded checker (exit 0).

This is a real packaged endpoint trial with synthetic caller data, not installed
Aurelia provider selection, UI outage recovery, or 0.6.25/0.6.26 executable
verification. The 0.6.25 release was blocked by an unrelated gateway failure.
Disk constraints prevented a current native build; no ledger status or version
changes. Installed HUD/provider selection and outage UI acceptance remain open.

### Packaged provider receipts

The [0.6.24 installed run](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239127055)
at [2f75266](https://github.com/Ag3nt47/consilium-ai/commit/2f75266a57ca98e62242e5d029fc130b4566d630)
passed on [Linux](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239127055/job/164870026480),
[Windows](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239127055/job/164870026350),
[Apple silicon](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239127055/job/164870026538)
and [Intel Mac](https://github.com/Ag3nt47/consilium-ai/actions/runs/53239127055/job/164870026437).
Each job checked the published package digest and installed version. All four logs
recorded the three-process denial, edit, retry, provider loss and reconnect checks.
Those runs predate the additional receipt checks below.

The updated probe checks a result ID, a key bound to the delivery and three
distinct card IDs. It varies which deadline comes first across the delivery,
approval message and grant. The result must be sent inside the delivery window
and expire at the earliest deadline, compared at millisecond precision.

In the first process a second message chain tries to use the already accepted
grant. The provider must refuse it, return the original result unchanged for an
exact retry and accept the second chain when only its grant changes. The
[installed workflow](../.github/workflows/installed-skills.yml) runs these
checks against digest-pinned 0.6.25 packages. The synthetic caller talks to
the installed executable over local pipes. Provider selection, on-screen outage
recovery and real Council handoff in Aurelia remain open.
