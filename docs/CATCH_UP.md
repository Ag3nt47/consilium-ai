# While you were away

After 20 minutes without you, Consilium offers a briefing the next time you use its window: a
"While you were away" button in the sidebar. Nothing opens by itself.

It lists, for each conversation, missions that ended, commands that failed and have not succeeded
since, commands that were cut off, answers that ended in an error, and who wrote. Below that come
the tasks finished on the shared board, and a button to what waits for you. What went wrong is
listed first.

- **No AI is asked.** `src-tauri/src/catch_up.rs` reads saved messages, command receipts, missions
  and the task board. It uses no tokens. The quoted line of each conversation is the first line of
  its newest message, and it is the AI's own claim, not something Consilium checked.
- **Being here** means using the Consilium window: a pointer move, a key, or coming back to it. A
  window left in front while you walk away counts as an absence.
- **Catch Me Up** in the command palette covers the last 24 hours when there is no
  pending absence briefing. The HUD describes the time covered. Only an absence
  briefing says how long you were away.
- **On the HUD**, choose “Brief me on the HUD” to send an overview and up to eight conversation
  updates. Aurelia draws them and tells them in captions or its voice. The overview counts
  omitted conversations separately from unread ones. A failed or interrupted command takes
  priority over a finished mission, even when both happened in the same chat.
- An absence is told for at most the last seven days, and at most 12 conversations in full.
- Keys and tokens are masked, as everywhere else.

## Local checks

`node --test tests/catch-up.test.mjs tests/scene.test.mjs` checks the panel summary and the
Aurelia scene contract. A fixture with twelve conversations places two command failures and
one warning after nine completed missions. The HUD puts both failures and the warning first,
keeps the spoken lines linked to their events and counts the four remaining conversations
plus three beyond the panel limit. Long titles leave space for the failure description.

## Installed checks

In the [Linux 0.6.22 trial](INSTALLED_WORKFLOW_TRIAL.md), a pointer move after
20 minutes of inactivity revealed the sidebar offer. Opening it showed the single
saved answer error. **Show in chat** returned to the conversation and cleared the
offer. The briefing made no new chat request.

A separate manual report delivered both conversations to Aurelia’s real bus.
A simulated HUD peer received the timeline and narration cues. Display and
speech on an installed HUD remain unverified.
