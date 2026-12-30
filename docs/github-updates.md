# GitHub updates on this computer

Open **Settings → GitHub updates**. Automatic checks run when the desktop starts and every six hours while it stays open. Turn them off to use **Check now** only. This setting is independent of Consilium, SwitchBlade and AI command-line updates.

Consilium checks public sources without sending your GitHub credentials. Each check contacts GitHub for the installed catalogue tools, linked items and cached repository inspections. A linked skill also requests its public path. REA uses the npm registry for the package matching the GitHub release. Rate limits and connection failures appear on the affected items.

## Choose what to follow

- **Catalogue tools** appear when detected. Their repository and numeric owner and repository IDs are fixed in the app. A missing version, changed owner, redirect or unsupported platform stops the update. A catalogue entry alone never installs anything.
- **Skills** need the original public repository and the exact file path, for example `skills/format/SKILL.md`. Consilium checks the default branch and downloads the text at a specific commit. Review the installed and proposed text before applying it. Only your approval can replace instructions. You can restore the previous version. Retired vault entries and disabled vaults stay out of use. If you delete a vault skill and reuse its name, link the new skill separately. Earlier approvals no longer apply.
- **Personal runbooks** appear under Skills. Consilium checks the library it opened at startup, including the fallback folder if the configured folder was unavailable. Links and approvals stay with that folder. Only regular Markdown files up to 16 KB are eligible. They follow the same review process and retain the original bytes for restore. Bundled runbooks update with Consilium.
- **Modules** need the repository and the signed package's release filename. A filename such as `report-{version}.json` follows stable releases such as `v1.2.3`. The existing module must already carry a verifiable signature. For older installations that stored only signer IDs, reinstall a trusted signed package once in Modules. Changes that expand access require manual review there.
- **Project releases** can be followed by repository and exact asset name, with the same optional `{version}` substitution. Consilium keeps the current and previous files in its own data folder under `github-updates`. The row shows the last saved location even while checks are paused or offline. Run **Check now** to verify the file there. Files are never unpacked or executed. Unlinking stops future checks and leaves downloaded files in place.
- **Inspected repositories** are checked for a newer default-branch commit. A branch tip alone cannot authorize replacing a checkout. To keep a published project build current, link its release asset. Your working folders, local edits and Git branches are left alone.

## Review and recovery

If Consilium cannot verify the module publisher list, the Modules section shows the error and module updates stop. Checks for tools, skills and projects continue. Once the publisher list is available again, use **Check now** to retry.

Consilium checks the public owner and repository ID, the exact release asset and its digest. A signed module can update immediately when its existing trusted signing key, module ID, version and permissions match. Checksum-only releases wait **72 hours** after publication or the last change to the file, whichever is later. A checksum confirms file integrity. It cannot independently authenticate the publisher.

The check considers stable versions among the 30 most recent releases. If the newest file is still waiting, an earlier eligible version can update first. A changed checksum on the same version restarts the wait when detected, even if the publication date stayed the same. Settings shows when the wait ends. Restarting Consilium keeps this history. **Check now** enforces the same rules.

Unsigned installers and installers that may need administrator access wait for your review. Current catalogue adapters require review. Windows or macOS can still ask for permission. Opening an installer, disk image or archive does not establish that setup completed. Finish it and run **Check now** to confirm the detected version. REA uses npm with install scripts disabled and may resolve dependencies. AnonRouter installs a local wheel without fetching dependencies.

If setup was interrupted and the reviewed file is missing or changed, the next check asks for a fresh review. For a managed project download, Consilium can recover a missing or edited file into a new folder. It leaves local edits in place and applies the same 72-hour wait to a replacement under the existing version.

For REA, Consilium compares the npm registry's workflow, repository, owner, commit and package digest with the pinned GitHub project and its release. That comparison still requires installer review. For ZIP files and AppImages, **Show download** opens the containing folder. Driver installation remains a separate manual step.

A skip applies only to the reviewed revision. Approval is bound to the installed item, proposed revision, source and contents. If any changes, check again. A failed download or failed verification leaves the installed item alone. If the repository moves or the publisher changes, verify the new source independently before linking again. No update source is inferred from a chat message, a project remote or a skill description.
