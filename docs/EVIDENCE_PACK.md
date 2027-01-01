# Evidence packs

A pack is a folder that shows what was checked in a project and what was found. It can be read and
checked on a computer without a network and without Consilium. Turn it on in Settings, Tools.

It holds a report (`report.html`, no scripts), the review of the whole project, the kept reviews of
its commits, every rule and whether it was on, the requirements the rules stand for and their state,
the last [defence drills](DEFENCE_DRILLS.md), which features were on, and the packages in the lock
files as CycloneDX 1.5. It holds no chat and no full path of your computer, and secrets are masked.
File names and short lines of code with findings are in it, so choose who gets one.

Packages are read from `Cargo.lock`, `package-lock.json`, `npm-shrinkwrap.json`, `poetry.lock`,
`uv.lock`, `go.sum` and pinned lines of `requirements.txt`; how many of its lines have no exact version
is said. Other lock files are named as missing.
Consilium makes no online package lookups.

## Compare an npm audit offline

In **Evidence packs**, under **Compare an npm audit offline**, choose a pack made on
this computer. Choose a previously saved npm audit JSON report (report format 2,
up to 8 MiB). For version matching, also choose the `package-lock.json` or
`npm-shrinkwrap.json` used for that audit (lock format 2 or 3, up to 20 MiB).
Choose **Compare locally**. Changing the selected pack clears both file selections.

Consilium checks the pack and its local signer before using its npm list. It
accepts a CycloneDX 1.5 list up to 16 MiB and 50,000 components. The report can
contain up to 20,000 package records and 50,000 installation paths. The comparison
runs in the window. It never runs npm, opens paths named inside the report,
uploads the files, or saves them in the pack. The signature covers the pack alone.

Each flagged installation path is matched against the supplied lock file. A
matching package name and version in the pack is a reason to review that package.
Different versions can indicate stale files or another project. Without the
matching lock file, only names can be compared. Missing paths, links, aliases and
unreadable entries leave gaps. For names with many versions, an ellipsis marks
a shortened list. Exact comparisons use all the listed versions.

Check that the report and lock file belong together and are current. Consilium
cannot establish that from either file. A pack may combine several lock files.
An empty report or no matching versions gives no assurance about unlisted
packages, other package managers, or how much the audit covered.

## Checking one

`MANIFEST.json` has the SHA-256 of every file and of the pack made before it. It is signed (Ed25519)
with a key this computer makes for this alone and never puts in a pack.

- In Consilium: **Check a folder…**
- Without it: `python3 verify.py` in the folder. The signature part needs openssl 3.0 or later; when
  that is absent (macOS brings LibreSSL, which cannot do it) the script says the signature was not checked
  and ends with 2 instead of 0. Without the signature, matching files prove little: somebody could have
  written the manifest anew.

Compare the fingerprint with the one shown in the Consilium that made the pack, over another way than
the pack itself. Anybody can sign with a key of their own.

A pack is the word of whoever has that computer. The time is its clock. It is not a certificate for
any standard, and a control marked "no finding" means that the rules for it found nothing.

Code: `evidence_pack.rs`, `evidence_components.rs`, `src/features/evidence-pack`.
