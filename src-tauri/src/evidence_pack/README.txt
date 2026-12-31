EVIDENCE PACK MADE BY CONSILIUM

This folder can be read and checked on a computer without a network and without Consilium.

  report.html        everything below in one page, without scripts
  statement.json     what the pack is about: the project, its commit, when, and with which version
  review.json        the review of the whole project by the rules
  changes.json       the reviews of single changes that Consilium kept
  rules.json         every rule, its requirement, and whether it was switched on
  controls.json      the requirements the rules stand for, each with what was found
  drills.json        the last practised attacks on Consilium's own guards
  switches.json      which features of Consilium were on
  components.cdx.json  the packages in the project's lock files (CycloneDX 1.5)
  MANIFEST.json      the SHA-256 of every file above, and of the pack before this one
  MANIFEST.sig       the Ed25519 signature of MANIFEST.json
  PUBLIC_KEY.pem     the key it was signed with

To check it:

  python3 verify.py

It ends with 0 when all is good, 1 when not, and 2 when there is no openssl 3.0 or later to check the
signature with (LibreSSL, which macOS brings, cannot). Then check it elsewhere. By hand:

  openssl pkeyutl -verify -pubin -inkey PUBLIC_KEY.pem -rawin -in MANIFEST.json -sigfile MANIFEST.sig

WHAT IT SHOWS. The files are as Consilium wrote them, and were signed with the key of that
computer. Compare the fingerprint that verify.py prints with the one in Consilium's window there.

WHAT IT DOES NOT SHOW. The rules look for known patterns; no finding does not mean no fault. Whoever
has the computer has the key, so the pack is that person's word and not that of a third party. The
time is that computer's clock. It is not a certificate for any standard.
