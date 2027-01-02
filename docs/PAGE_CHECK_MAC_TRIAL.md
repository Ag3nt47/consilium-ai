# macOS real-browser page-check trial

**Status:** source correction proposed; native source trial pending. Published
installer browser acceptance is still open. This does not change Stage 3.

## Reproduced published-package failure

The installed 0.6.25 tool failed on both Apple Silicon and Intel even though
Chrome had rendered the synthetic heading. The diagnostic matrix at
[#945](https://github.com/Ag3nt47/consilium-ai/pull/945) used distinct disposable
profiles and the same offline file. Chrome 159.0.8154.59 returned 2 for the
baseline, longer virtual budget, wall-time budget and load-only variants. On
both runners it returned 0 only when the otherwise identical baseline added
`--use-mock-keychain`. The heading was present in all five cases. The original
packaged check still failed.

- [Apple Silicon job](https://github.com/Ag3nt47/consilium-ai/actions/runs/53250311869/job/164905835841)
- [Intel job](https://github.com/Ag3nt47/consilium-ai/actions/runs/53250311869/job/164905835791)

Chromium's [test launcher](https://chromium.googlesource.com/chromium/chromium/+/HEAD/chrome/test/base/test_launcher_utils.cc)
uses its mock keychain on macOS to avoid permission dialogs. The tool already
creates a temporary profile and disables extensions, background networking
and sync; it has no requirement to access credentials from a person's browser.
The change passes that switch only for Darwin, in the existing isolated
headless process, retaining the original nonzero-exit and timeout handling.
Linux and Windows behavior is unchanged. These trials do not show that every
browser process failure is a keychain problem, and this is not a general
browser security sandbox.

## New source acceptance

The dedicated [native source workflow](../.github/workflows/page-check-browser.yml)
runs the actual checked-out Bash script using the installed Chrome executable
on both macOS architectures. It requires real JavaScript-rendered text, a
reported JavaScript fault, blank-page failure and refusal of an external URL,
and compares the synthetic file before and after each run. The script and
browser SHA-256 are recorded. A stand-in also checks that the mock-keychain
argument is limited to Darwin and other isolation arguments remain.

This is a source test, not a release installation test. The 0.6.25 installer
remains unmodified. Re-run the installed-skills browser trial using a newly
published build containing the fix, after verifying its exact installer
digest and version. No model, personal browser profile, real account, or
network-dependent page is required.
