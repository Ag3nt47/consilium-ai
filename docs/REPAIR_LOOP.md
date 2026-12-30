# Test-first repair

You name a fault and the command that runs your tests. The AIs then work in a copy of the project:

1. The command runs on the project as it is. If it already fails, that failure is the test.
2. Otherwise the AIs write a test, until the command fails because of it.
3. Then they repair the program until the command passes. The tests, and the files that decide how
   tests run, are put back before each run, so a repair cannot change the test that proves it.
4. The command runs once more. A result that depends on chance is not accepted.
5. The [rules for changes](CHANGE_REVIEW.md) read the result. A serious finding is not accepted.
6. The result is a branch, `consilium/repair-…`. You read the change and merge it, or remove it.

It is off by default (Settings, Tools). Nothing begins without your yes in Consilium's window, on a
card that names the fault, the project, the exact command and how often it may run. When a check that
Consilium ran in a chat fails, it offers a repair there; that is a question as well.

What it does not promise: a passing test shows that this test passes. The command is your own and
runs on your computer with your rights, in the copy and not in a sealed box. Commands Consilium holds
to be risky are refused.

Code: `repair_loop.rs`, `night_copy.rs`, `src/features/repair-loop`.
