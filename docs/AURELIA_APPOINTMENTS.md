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

Run `node scripts/check-aurelia-provider.mjs path/to/consilium` against a local build. The check starts two fresh children with synthetic fixtures. It tests denied and expired decisions, incompatible descriptors, changed content, three cards, repeat delivery, clean shutdown and a new session.

On Linux the isolated provider passed 19 Rust tests and Clippy. Four additional child processes exercised simultaneous sessions, one-second expiry, a refused deadline extension and a new decision after reconnecting. These runs used the provider code in a standalone executable. An installed HUD, a live Council handoff and a matched Windows and macOS trial remain open. The separate [scene interface](AURELIA_SCENES.md) handles AI-written presentations.

The same checker also passed against the [installed Linux 0.6.22 executable](INSTALLED_MODEL_TRIAL.md).
Two real provider processes handled synthetic grants, refused expired and changed
records, returned the three expected cards and closed on EOF. The second process
rejected the first instance's grant. This exercises the packaged Consilium endpoint.
Choosing that provider and handling its loss in the installed Aurelia app remain open.
