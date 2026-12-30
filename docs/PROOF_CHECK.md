# Check proofs with Lean or Coq

Has the Lean 4 or Coq (Rocq) that is installed on this computer go through a proof from the chat, and says what it proves and what it takes for granted. Off until you turn it on. Consilium installs neither of them.

## How it goes

1. Open "Check a proof". It lists the ```lean and ```coq blocks of the conversation. You can also write one there.
2. You see the whole text and the program that will read it. After "Check it", the system's own dialog asks once more, with the program, the first lines and any libraries.
3. The checker runs in a folder of its own for at most two minutes. The folder is deleted afterwards.

## What the result means

"No error" is not yet a proof, so each named theorem is asked what it rests on.

| Result | Meaning |
| --- | --- |
| Proved | No gap, and nothing assumed beyond the checker's own logic. |
| Proved with assumptions | Correct only if the listed axioms are true. `native_decide` counts here too. |
| Not finished | A gap was left open (`sorry`, `Admitted`). |
| Not proved | The checker does not accept the text. The notes name the lines. |
| No named theorem | No mistake, but nothing that can be asked about. |

Under each theorem stands what it says in the checker's own words. Read it: a correct proof of another statement does not help you. A text can also define signs of its own, so that `2 + 2 = 5` stands for something true. The result then has a note about it.

## Safety

A proof can tell its checker to run code. A text with a command for that (`#eval`, macros, `initialize`, `IO`, anything under `Lean`, `Declare ML Module`, `Redirect`, `Print Universes` and others) is refused before anything starts, and so is one that switches a check off. This is a list of known words and not a sandbox: the checker runs as you, so read a proof from a source you do not trust before you allow it. The project's own built libraries are used only if you say so for that check, because loading them can run their code.

A Lean version manager (elan) downloads missing versions by itself. Consilium passes it over and starts an installed version directly, the one that the project's `lean-toolchain` names if it is there.

The result is kept in `proofs.json`; the proof is not.

Code: `proofs.rs`, `src/features/proofs/`. Browser demo: `?proofs=1`. With real checkers: `cargo test --lib with_the_real_checkers -- --ignored --nocapture`.
