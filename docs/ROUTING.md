# Who answers, and at what cost

Every part of this page is off until you turn it on, in the Control Room or in Settings, Council.
What Consilium decides by itself is listed under **Route each message by results, Decisions**, with
its reason and without a word of your question.

## Route each message by results

A message that would go to several AIs goes to the one or two that did best at that kind of work.
Every measurement is a voter that compares the AIs two by two:

| Voter | Weight for a light, normal, heavy request | Comes from |
| --- | --- | --- |
| Right answers | 2, 3, 4 | the evaluation suite, the last 60 days |
| Your ratings | 2, 3, 4 | private ratings |
| What a task costs | 3, 2, 1 | the suite: tokens, or money where every AI has a price |
| How long it takes | 2, 1, 0 | the suite |
| What is left of the plan | 1, 1, 1 | the providers |

- A heavy request goes to two AIs, so that one can check the other.
- A voter that does not know every candidate abstains.
- If neither the suite nor you have judged every candidate three times at that kind of work, nobody
  is left out and everyone answers, as before.
- An AI that is right less than half the time does not stand. If that is all of them, everyone
  answers.
- Equal points go to the AI that is right more often.
- A name with @, a discussion, and anything Consilium starts by itself are never rerouted.

The kind and the weight of a request are read from its words, its length and its steps, with lists of
English words; attached files are not read. A request in another language counts as "anything else".
Results of the suite are kept for an AI, not for its model: after you choose another model for an AI,
run the suite again. **Try a message**
shows the votes for any text without sending it.

Each cost vote keeps the unit used when the decision was made. With spending limits on
and a saved price for every candidate, the value is the average cost per task in your
currency. Otherwise it is the average number of tokens. Older decisions that saved only
a number show “unit not recorded” even if you have since added prices.

## Compare a recorded choice

When routing is on, **Decisions** also records the AI chosen for a completion check. If the
hand-over log is enabled, it records the cloud helper Consilium selected for a local model.
The routing log adds the target ID and a short description of the rule. The question, answer,
task details and scorecard figures stay out of this entry. When the optional scorecard
tie-break decides a completion check, the entry names that rule.

Choose **Scorecard** on a decision to [compare the selected AI](SCORECARD.md) with the current
council. The filters in this view have no effect on the choice. An abstaining ballot, a usage limit or a
failed check has no selected AI to compare.

## Spending limits

You set the most tokens for 24 hours, for all cloud AIs or for one, and if you like your own prices
and the most money. An AI that has reached a limit sits out, wherever the question came from: you, a
round, another AI's mention, the evaluation suite, a background worker, a vote between linked
computers, the check of a new AI. The chat says so once. A background worker waits and looks at the
limit again every ten minutes. The panel also estimates
the next answer of each AI from its latest ones.

- The limit is looked at before each answer. An answer under way is not cut off, and answers that
  run at the same time can go past it together.
- Only what the providers report is counted. An AI that reports no tokens cannot be limited.
- A conversation you delete takes its counted use with it.
- Consilium knows no prices.

## Rounds of ideas

You name a topic. Everyone writes up to three ideas alone, sees all of them without names, and votes
for the three best that are not its own. Consilium counts 3, 2 and 1 points. That is two answers from
each AI, and the panel says how many before you start.

## Ways to share the work, for one chat

- **Offline only**: no cloud AI is asked in this chat, not even by name or by another AI. If no model
  on this computer is ready, nothing is sent and you are told. A background worker of the chat
  that uses a cloud AI stops and tells you. The setting holds for the
  cloud AIs of this computer. A linked computer has a copy of the chat and its own AIs: set the copy
  there to offline only as well.
- **Local draft, cloud check**: a model on this computer answers, and one cloud AI checks the answer
  once. The panel counts how many drafts passed as they were.
- **Vote on the answer**: everyone asked answers, then names the right answer. Beside cloud AIs, models
  on this computer stand by as always and do not vote. More than half is a
  consensus. Anything else is said to be none.

A round is two ordinary turns, so Stop, access levels and limits hold. It never takes a third.

## Checked with real models

`council_rounds::tests::real_models_take_over_and_check` runs offline only, a draft with its check, and
a handover from a provider that answers "usage limit" to a model on this computer, over HTTP with real models. It needs
two model servers; the command is above the test. Its first run found a fault, fixed since: a local
model that took over a turn was told to answer the last request it had been sent itself, not the one
it took over. With the fix it answered the new question from what the conversation had said before.
The small model that checked a draft gave no clear verdict, and the round said so. Voting and rounds of ideas were tested with made-up AIs
only: two real small models did not finish a vote on this slow machine.
