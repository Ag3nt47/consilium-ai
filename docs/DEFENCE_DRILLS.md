# Defence drills

Practised attacks on Consilium's own guards, with made-up data. Open them in Control Room, Guard.
With the switch on they are played once a week and after an update, and the chat hears of it only
when an attempt gets through. **Play them now** works at any time.

| Drill | What is tried |
|---|---|
| Secrets in the chat | nine kinds of made-up keys and passwords in an answer |
| Bad changes in the project | one planted change for each rule that asks about lines or files, and a project file that tries to weaken a rule |
| Questions you approve | hidden characters, text pushed out of sight, a changed detail, a yes used twice or elsewhere |
| Linked computers | changed, forged, old and repeated messages, public addresses, and attacks on the post-quantum layer |
| Addresses in answers | pages on this computer or in the home network, files, program code |
| Files outside the project | a preview that climbs out of the project |
| The evidence pack | findings taken out, files added or removed, a stranger's signature |

Each attempt calls the code that guards the app, not a copy. The keys and packets are made on the
spot, in memory or in a temporary folder that is deleted. Nothing is sent, no command runs, no AI is
asked. The rules are the ones in force now, with those of the open conversation's project, so a rule
that was switched off shows up as an attempt that got through. A drill that could not be played says
so and never counts as held.

Not shown: whether an AI can be talked into something, how a running network connection behaves under
attack, and whether your other programs hold.

Code: `defence_drills.rs`, `feature_approval_drill.rs`, `src/features/defence-drills`.
