# Test-first repair

You name a fault and the command that runs your tests. The AIs then work in a copy of the project,
which has what is committed and nothing else:

1. The command runs on the project as it is. If it already fails, that failure is the test.
2. Otherwise the AIs write a test, until the command fails because of it.
3. Then they repair the program until the command passes. The tests, and the files that decide how
   tests run, are put back before each run, so a repair cannot change the test that proves it.
4. The command runs once more with nothing in the copy but the committed files. A result that depends on
   chance, or on a file Git ignores, is not accepted.
5. The [rules for changes](CHANGE_REVIEW.md) read the result. A serious finding is not accepted.
6. The result is a branch, `consilium/repair-…`. You read the change and merge it, or remove it. The
   copy is deleted.

Tests are known by their names and folders, and in Rust also as `#[cfg(test)]` modules inside a source
file. A new test always goes into a file of its own. Tests written inside source files of other
languages are not told apart from the program, so look at the change before you merge it.

It is off by default (Settings, Tools). Nothing begins without your yes in Consilium's window, on a
card that names the fault, the project, the exact command and how often it may run. When a check that
Consilium ran in a chat fails, it offers a repair there once that work is committed; that is a question
as well, and if the command passes in the copy no AI is asked. Switching it off ends a running repair
after the step it is at.

What it does not promise: a passing test shows that this test passes. The command is your own and
runs on your computer with your rights, in the copy and not in a sealed box. The copy uses the packages
(`node_modules`) and the Rust build folder your project has, so a run can write there. The AIs work with
the access you gave them in Settings. Commands Consilium holds to be risky are refused.

Code: `repair_loop.rs`, `night_copy.rs`, `src/features/repair-loop`.
