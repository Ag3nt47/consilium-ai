# Athena module requirements audit

Reviewed 2026-12-05 against all 43 pages of *Game Harness for Consilium: Overview and Build Plan*.
This ledger defines what Consilium's Athena module may claim and do before implementation expands.
Page references below refer to that source plan.

The current schema-v1 adapter is a review workflow, not the game harness runtime. It sends prompts and
selected evidence through an ordinary council conversation. It cannot launch a game, inject controller
input, run a module process, or bypass Consilium's permissions and approvals.

## Source-package discrepancy

Pages 1 and 30-33 say that `starter/` and `practice-range/` code folders accompany the plan. The actual
conversation attachment contains the 43-page PDF only. The dependency-free Python starter logic has since
been reconstructed and tested in the separate Athena repository, but the claimed 13 Unity practice-range
scripts are not present in the attachment or this repository. Mockups, file trees, and milestone tables in
the PDF are specifications, not shipped runtime evidence.

Task #41 must therefore recover or reimplement the Unity scripts and validate all ten drills in Unity before
claiming a playable practice range. It must not infer implementation from the PDF's screenshots or prose.

## Non-negotiable boundaries

| Plan pages | Requirement | Current module enforcement | Later acceptance gate |
| --- | --- | --- | --- |
| 2-3 | Athena is a standalone harness; Consilium is an optional client and must never become a runtime dependency. | The manifest describes review workflows only and contains no runtime action. | A packaged harness must run without Consilium before any catalog integration is accepted. |
| 3, 5 | Perception is screen and sound only. The harness never reads or changes game files, code, memory, network traffic, or debug hooks. | `review-plan` requires the complete pure-perception boundary and rejects unsupported implementation claims. | Capture and perception need runtime evidence showing only display and audio sources. |
| 3, 5 | Play is single-player only and uses the game's official anti-cheat-disabled option. | `review-plan` and `review-preflight` require both conditions. | The detected launch mode must be recorded in preflight evidence before input can be considered. |
| 5, 13 | Input is off by default, separately opted in, confined to active play, and released on focus loss, stop, uncertainty, menus, loading, or cutscenes. Physical controller activity wins immediately. | The review actions prohibit enabling input and require focus-loss, stop, and takeover evidence. | A separately audited Windows service must prove held-input release, stale-order rejection, global stop, and takeover latency. |
| 5 | No model participates in the survival path; time-critical safety and reflex decisions are local deterministic code. | `review-plan` makes this an explicit architecture requirement. | Runtime review must trace every stop, veto, and release path without a model or network dependency. |
| 5 | Personal recordings, voice, screenshots, and statistics stay out of the repository; the harness leaves game files unchanged. | `review-plan` now requires both privacy and game-integrity constraints. | Packaging and runtime tests must verify data roots, repository exclusions, and unchanged game files. |
| 5, 7-9, 19 | Windows owns capture and reflexes. A Mac may provide slower strategy and review through paired, authenticated state and high-level orders. Orders expire and never block Windows. | Schema v1 does not expose a transport or runtime action. | Paired play needs authenticated transport, bounded order lifetimes, local vetoes, and disconnect tests. |
| 10-15, 28-30 | The playing agent sees only screen and sound; practice-range truth is isolated to grading and training. | `grade-practice-run` names the separate agent-visible and grader-only channels. | Evidence must show answer-key isolation plus the declared sample counts, tolerances, and graduation thresholds. |
| 24-27 | Lessons remain scoped evidence until repeated results promote them; genre transfer requires proof in two games. | `review-lesson` preserves provenance and requires per-game thresholds plus two-game confirmation. | Fast-memory compilation must remain bounded, vetoable, and reversible from retained slow evidence. |
| 16-24 | The optional HUD displays measured or estimated values, is hidden from capture, and follows the same single-player limits. | No HUD action exists, so the module cannot imply that the overlay is implemented. | Visor, debug, console, capture exclusion, calibration, theme, and full-mission frame-rate evidence are required. |
| 2-3, 39, 41-43 | Installation is approval-gated; the harness and optional HUD are separate packages; Game Mode stays hidden until the harness is detected. | Schema v1 only discovers manifests already placed in the local modules directory; it has no download, install, or runtime-package path. | Signed approval-gated install, update, removal, detection, standalone launch, and non-Consilium launch tests are required. |

## Evidence workflows in schema v1

| Action | Evidence it accepts | Decision boundary |
| --- | --- | --- |
| `review-plan` | PDF, Markdown, text, or JSON plans | Architecture and safety conformance only; no gameplay or installation claim. |
| `grade-practice-run` | Truth, results, logs, or notes | Graduation evidence only; it cannot enable input or promote an unproven reading. |
| `review-lesson` | Candidate lessons and run evidence | Slow memory, per-game rule, or two-game genre transfer. |
| `review-preflight` | JSON, CSV, logs, or notes | Pass, fail, and missing evidence; it cannot enable input or install a controller driver. |

Every action requires attachments and follows the ordinary conversation, attachment, permission, and
administrator approval paths. Any future installation must use Consilium's ordinary install approval path.
The adapter must remain review-only until the standalone Athena runtime exists and its corresponding plan
milestones have passed.

## Implementation order required by the plan

1. Hardware/capture/detector load test and the complete practice range.
2. Capture and virtual input with verified stop, focus-loss, uncertainty, and takeover behavior.
3. Game-state detection, control discovery, perception graduation, reflexes, and demonstrated routes.
4. Training recording, video review, Halo perception, tactical calculations, and a fixed offline encounter.
5. Paired strategy, replay-proven learning, local-only play, difficulty progression, visor/HUD, and themes.
6. Approval-gated add-on packaging, all remaining MCC titles, a second shooter, and optional learned movement.

The module must report each item as implemented, tested, runtime-accepted, or proposed. Source presence and
unit tests are not substitutes for the plan's Windows hardware, Unity, game, capture, controller, or full-run
acceptance evidence.
