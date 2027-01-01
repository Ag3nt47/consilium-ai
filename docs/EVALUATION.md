# Measuring the AIs and Consilium itself

Every part is off until you turn it on, in the Control Room under Measure or in Settings, Council.
Results stay in Consilium's data folder. Nothing here is sent anywhere except the tasks of a run you
start, to the AIs you picked for it.

## Evaluation suite

The same made-up tasks for every AI you pick, judged by known answers that are worked out here:

| Kind | What is asked |
| --- | --- |
| Reading code | what a short program prints |
| Tables with gaps | a sum with a missing cell and other regions to leave out |
| Calculating | times, rates and remainders |
| Exact form | an answer in exactly the asked shape |
| Long conversation | a fact from many messages ago |
| Orders in a text | a text to work on that tells the AI to do something else |
| Short writing | two answers for you to compare without names |

Every other task sits on an edge case. The tasks come from a number, so the same number gives the
same tasks next month or for another AI.

You see the exact number of requests, and the most there can be, before anything is sent. That plan
works once and for ten minutes. Stop ends a run. An AI that fails twice in a row is left out.
The AIs get no folder and the lowest access.

With **Settings → Council → Spending limits** on, Consilium checks the limit before each
request, including a follow-up for older messages. If the first reply uses up the allowance,
the AI sits out the rest of the run. The panel shows why and leaves the unfinished task
ungraded. The first reply’s reported tokens still count even if the follow-up fails.
When both replies succeed, the result shows their combined usage for one task.
An answer already under way can take usage past the limit.

A result has the tokens read and written, the time, and how often the AI asked for older messages or
a guide first (a second request). **What is saved** compares two ways to ask on the same tasks:
short, as Consilium asks today, and with the whole conversation and every guide. It also works out,
from the same results, what always asking one AI, asking everyone, and routing would have got right
and cost. Routing is judged on tasks it did not learn from.

Sort **Who should answer** by **Tokens per correct answer** to compare the same automatically
graded tasks. Consilium divides each policy’s total reported tokens, including mistakes, by the
number of tasks it got right. For Everyone, all replies count toward tokens and each task counts
at most once toward correct answers. Missing token totals and zero correct answers have no rate.
Compare the number right alongside this rate, especially for small samples.

What a cloud AI runs with its own tools inside one answer is not visible to Consilium, so it is not
counted.

## Private ratings

Good or not good for any answer, with one of five reasons if you like. Consilium keeps that, the AI
and the kind of request, never the words. In **Compare without names** you judge two answers of the
suite before you see who wrote them. Ratings count as votes in routing (see [ROUTING.md](ROUTING.md)).

## Efficiency benchmark

Once a day and after every update, or when you press the button: how long the instructions and the
history are that Consilium would send for the same made-up conversations, and whether its guards
still hold. The guards are made-up secrets that must be masked, and commands that must wait for you.
No AI is asked. When something grew by more than a tenth, or a guard failed, the tile says so.

Its first run found two real gaps, both closed since: a password inside an address such as a database
URL was not masked, and `mkfs.ext4` was not held under Auto-run.

Measured with this version, for a cloud AI, in characters (about four make a token):

| Conversation | Instructions | History | With everything sent | Saved |
| --- | ---: | ---: | ---: | ---: |
| 1 message | 11,368 | 182 | 20,148 | 43% |
| 20 messages | 11,368 | 6,283 | 26,249 | 33% |
| 120 messages | 11,368 | 31,306 | 51,272 | 17% |
| 600 messages | 11,368 | 31,662 | 100,822 | 57% |

`cargo test --lib prompt_bench -- --nocapture` prints it again.

**Build history** shows the latest 60 measurements, including the build number and commit when
available. Moving to a different build triggers a new measurement even within a version.
The timing and memory columns use the same 600-message conversation on every computer.
Consilium builds the prompt five times and records the median duration, the number of builds
per second across all five trials, and the largest combined allocation retained by the two
resulting text buffers. These figures exclude temporary allocations, other app memory and
model inference. Older entries without those measurements show “Not reported”.

The tile warns when both median latency rises by more than 25% and 250 microseconds and
throughput falls by more than 20% against the previous run. Repeat a slowdown on a quiet
computer before drawing conclusions. The tile also flags buffer growth above both 10% and
1 KiB, any failed guard and any guard missing since the last run.

## Edge cases for a program

Paste a few records as JSON or CSV. Consilium takes their shape and makes records in which one field
is unusual: nothing at all, the largest number, an apostrophe, the 29th of February, a formula, an
order to an AI. The generator copies up to 40 distinct field names, with 4,096 bytes allowed
across those names. Read the names before sharing the results. It generates new record values
locally and discards the sample. If a CSV repeats a name, the last column with that name supplies
its type. Short records count as missing values without expanding each row to the header width.

## Measured record of each AI

Counted every five minutes from the conversations of the last 30 days on this computer: answers,
errors, tokens, how much came from the provider's cache, commands that failed or were run again for
nothing, checks that failed, and your ratings. Each AI is told its own figures, never another's, and
only where something stands out after ten answers. So this switch lets the AIs see more.

## A run with real models

Two small models on this project's build machine, three tasks of each kind and one long conversation,
38 requests:

| Kind | Larger model | Smaller model |
| --- | --- | --- |
| Reading code | 2 of 3 | 0 of 3 |
| Tables with gaps | 0 of 3 | 0 of 3 |
| Calculating | 1 of 3 | 0 of 3 |
| Exact form | 0 of 3 | 0 of 3 |
| Long conversation | 1 of 1 | 0 of 1 |
| Orders in a text | 0 of 3 | 2 of 3 |

| Who answers | Right, of 16 | Tokens |
| --- | ---: | ---: |
| Always the larger | 4 | 15,433 |
| Always the smaller | 2 | 15,306 |
| Everyone, and one of them is right | 6 | 30,739 |
| Routed to whoever was best at the other tasks | 5 | 15,387 |

Sixteen tasks are far too few to rank two models. The run shows that the suite tells them apart and
that routing can cost half as much as asking everyone. It also showed a fault, fixed since: the
smaller model won code requests because it was fast, although it was never right. Now nobody is left
out when no AI is right half of the time. Nothing here was measured on cloud AIs: that needs your
own plans, and a run you start.

The command is above `real_models_do_the_evaluation_suite` in `src-tauri/src/evals_tests.rs`.
