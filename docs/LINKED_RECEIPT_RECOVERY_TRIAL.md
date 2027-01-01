# Linked receipt recovery trial

The restart queue could retain a copied command report even when live delivery would leave it visible without waking an AI. On the unmodified queue, ordinary copies, forwards missing a trigger and legacy copies missing both source and trigger each retained both saved targets. The same reports also remained ahead of a separate pending request for one target.

Recovery now matches a queued local event ID in the same conversation and applies the live native receipt and Signal-origin checks. It leaves the journal intact. The existing rule for flagged peer receipts still honors Stop and follows imported Signal origins even through a source alias.

## Regression checks

A standalone Rust test exercised sixteen synthetic cases against the receipt parser, dispatch origin traversal, queue pruning and recovery code. Each case ran with two saved targets and again with a second request on one target. All sixteen passed.

| Saved event | Expected result |
| --- | --- |
| Ordinary copy, forwarded copy, legacy copy or copy of another machine's Signal follow-up | Retire the report and keep the other request |
| Genuine local Signal follow-up | Keep the receipt unless explicitly stopped |
| Explicitly stopped local Signal follow-up | Retire the receipt |
| Incomplete text, local command report or direct Signal message quoting a receipt | Keep the dispatch |
| Different conversation, source alias or missing event without Stop or a resolvable imported Signal root | Keep the dispatch |

Four additional checks covered saved peer flags. When the original local ID was absent, a source alias leading to an imported Signal request retired the receipt, while a local Signal origin preserved it. A flagged entry with incomplete text and a resolvable imported Signal root still retired, as did a stopped receipt with no remaining event. These checks covered pruning directly.

The standalone test used inert strings and stubbed unrelated services. It ran no commands from messages and used no linked devices. The native engine regression extends `a_linked_computers_command_report_wakes_nobody_here` for all three copied forms and mixed queues, and `copied_signal_command_receipts_do_not_queue_a_second_answer_on_the_mirror` for the imported alias case. The full native app suite and a paired-device restart remain separate checks. No acceptance status changes here.
