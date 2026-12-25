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
- **Any time:** "Catch Me Up" in the command palette covers the last 24 hours.
- **On the HUD:** "Brief me on the HUD" sends the same briefing to Aurelia as a storyline. Aurelia
  draws it and tells it, in captions or its voice.
- An absence is told for at most the last seven days, and at most 12 conversations in full.
- Keys and tokens are masked, as everywhere else.

## Not verified

The button after a real absence in the installed app, and the storyline on a real HUD. The rules
are covered by tests, and the panel was driven in the browser demo.
