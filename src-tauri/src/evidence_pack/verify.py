#!/usr/bin/env python3
"""Checks this evidence pack without Consilium and without a network.

    python3 verify.py            (in the folder of the pack, or: python3 verify.py <folder>)

It only reads. It needs Python 3.8 or later. When the program openssl (3.0 or later) is there, it
also checks the signature; otherwise it says that the signature was not checked.
"""
import base64
import hashlib
import json
import pathlib
import shutil
import subprocess
import sys

SIGNED = {"MANIFEST.json", "MANIFEST.sig", "PUBLIC_KEY.pem"}


def main():
    folder = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).parent).resolve()
    faults = []
    try:
        text = (folder / "MANIFEST.json").read_bytes()
        manifest = json.loads(text)
        listed = {entry["path"]: entry for entry in manifest["files"]}
    except (OSError, ValueError, KeyError, TypeError) as error:
        print("NOT GOOD: the manifest cannot be read:", error)
        return 1
    for name, entry in listed.items():
        path = folder / name
        if "/" in name or "\\" in name or name.startswith("."):
            faults.append("the manifest names a file outside the pack: " + name)
        elif path.is_symlink() or not path.is_file():
            faults.append("missing: " + name)
        elif hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
            faults.append("changed: " + name)
    for path in sorted(folder.iterdir()):
        if path.name not in listed and path.name not in SIGNED:
            faults.append("not part of the pack: " + path.name)

    key = base64.b64decode("".join(line for line in (folder / "PUBLIC_KEY.pem").read_text().splitlines() if "-----" not in line))
    signer = hashlib.sha256(key[-32:]).hexdigest()
    openssl = shutil.which("openssl")
    if openssl is None:
        signature = "NOT CHECKED: the program openssl is not here"
    else:
        done = subprocess.run([openssl, "pkeyutl", "-verify", "-pubin", "-inkey", str(folder / "PUBLIC_KEY.pem"), "-rawin",
                               "-in", str(folder / "MANIFEST.json"), "-sigfile", str(folder / "MANIFEST.sig")], capture_output=True, text=True)
        signature = "good" if done.returncode == 0 else "NOT GOOD (or this openssl is older than 3.0)"
        if done.returncode != 0:
            faults.append("the signature does not fit")
    for fault in faults:
        print("NOT GOOD:", fault)
    print("Files:", len(listed), "listed,", "all unchanged" if not faults else "see above")
    print("Signature:", signature)
    print("Signed by the key", signer)
    print("Compare that with the fingerprint in the Consilium that made the pack. Anybody can sign with a key of their own.")
    return 1 if faults else 0


if __name__ == "__main__":
    sys.exit(main())
