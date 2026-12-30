# Votes among linked computers

One question, two to six answers, and one ballot from one AI on each computer. Control Room, Reach,
"Votes among linked computers" (`?fleetvotes=1` in the browser demo). Code:
`src-tauri/src/fleet_votes.rs`, `src/features/fleet-votes/`.

- The switch is off by default. It is each computer's own consent: while it is off there, that
  computer is not asked, and a question that arrives anyway is dropped without an answer.
- Only the person starts a vote. Nothing is done with the outcome; it is told in the conversation
  the vote was asked from.
- An answer needs more than half of ALL computers that were asked. Two of five that happen to be
  awake decide nothing. A vote ends early when no answer can win any more, and after five minutes
  in any case. It then names who sent no ballot.
- One ballot for each computer, and only from one that was asked. The link proves the sender. A
  second ballot, a late one, or one for an answer that was not offered does not count.
- The AI is the first council member on that computer that can answer now. It gets the question and
  the answers as text to judge, and no files. A reply without one clear number is no ballot.
- Each ballot counts against that AI's plan, one at a time on each computer.
  At most three questions of linked computers wait there; the next one gets no ballot, with the reason.

Votes are kept in `fleet-votes.json`, the newest 60. A restart does not lose one: ballots that still
arrive in time count, and otherwise it ends with what it has.

The packets have their own kind (`mesh_vote_v1`), which older versions drop. Question and ballot
are tested over a real link between two ends on one machine, with a made-up ballot. Two physical
computers and a real AI's ballot have not been tried.
