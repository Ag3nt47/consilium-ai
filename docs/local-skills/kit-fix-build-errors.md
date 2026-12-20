# Fixing a build or test that fails

Read the first error, match it to a known cause, make one fix, run again. Covers the common ones.
Keywords: error, fails, failed, broken, crash, bug, debug, does not compile, won't build, exception, traceback, panic, not found, undefined

## Method

1. Run the failing command again with short output: `<command> 2>&1 | head -40`
2. Take the FIRST error. It names a file and a line.
3. Read 10 lines around that line (see `kit-find-code`).
4. Make one fix (see `kit-edit-files`). Run the same command again.
5. A different error now means progress. The same error twice means that fix was wrong: undo it
   and try another. After two wrong fixes write `BEYOND: #n - <the error line>`.

## Common errors and what they mean

| Message contains | Cause | Fix |
|---|---|---|
| `cannot find`, `not found in this scope`, `is not defined`, `NameError` | A name is misspelled or not imported | Search for where it is defined, then import it or fix the spelling |
| `unresolved import`, `Cannot find module`, `ModuleNotFoundError` | Wrong path, or a package that is not installed | Check the path first. A missing package needs the human: don't install by yourself |
| `mismatched types`, `is not assignable to type`, `TypeError` | A value of the wrong type | Read both types in the message; convert the value or change the declared type |
| `expected N arguments`, `missing 1 required` | A function's parameters changed | Read the function's definition and update the call |
| `borrowed value`, `moved value`, `cannot borrow` (Rust) | Ownership | Use `.clone()` on a small value, or take `&` in place of moving |
| `unused variable`, `never read`, `is declared but` | Only a warning unless the build turns warnings into errors | Remove it, or prefix the name with `_` |
| `SyntaxError`, `expected ;`, `unexpected token`, `unclosed delimiter` | A bracket, quote or comma is missing | Look at the line named AND the line before it |
| `Permission denied`, `EACCES`, `Access is denied` | The file or folder is protected, or a program has it open | Don't use sudo or admin by yourself. Say so in one `REQUEST:` line |
| `address already in use`, `EADDRINUSE` | An earlier run still holds the port | Use the project's stop command, or another port |
| `command not found`, `is not recognized as` | The tool is not installed or not on PATH | `BEYOND: #n - needs <tool> installed` |
| `No space left on device`, `ENOSPC` | The disk is full | Tell the council in one line; Consilium has a clean-up it can run |
| `Killed`, `out of memory`, `OOM` | Not enough memory | Close nothing by yourself; report it in one line |
| `lock file`, `Blocking waiting for file lock` | Another build is running | Wait for it; don't delete the lock |

## Tests that fail after your change

- Read what was expected and what came back. Decide which is wrong: the code or the test.
- Change a test only when the request changed what the code should do. Never delete or skip a
  test to make the run pass.

## Things that waste time

- Rerunning the same command hoping for another result.
- Fixing a later error before the first one.
- Changing many files at once: you can't tell which change helped.
