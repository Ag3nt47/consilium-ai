# The live monitor

A drawer (Control Room, or `?monitor=1` in the browser demo) with four things:

- who is writing, and how many characters a second. An AI that sends its answer whole has no speed;
- for each AI, the wait for its first words and for the whole answer: the middle of its last 20;
- the connectors, and how often each had to be started again;
- the linked computers, with the round trip over the last minutes.

Answer times cover turns on this computer. A reply from a linked computer leaves the local timer
and draft speed unchanged, even when both computers use the same AI in the same chat.

It measures from what the window hears anyway, from the moment the window opened, and saves nothing.
It draws once a second at most and stands still in a hidden window. Escape closes it. Its left edge
sets its width with the mouse or the arrow keys, and the width is remembered.

Code: `src/features/live-monitor/`.

## Automation controls

Open **Automation controls** in the live monitor to check three independent settings. Choose **Turn off** and confirm the scope. Each change lasts until you turn the setting on again in its original location.

- **Auto-run in this chat** removes this computer’s grant for the current conversation, including the chat’s Full capacity grant. Use the composer to grant it again.
- **Full-capacity commands** turns off automatic command boxes for Full-capacity AIs across chats owned by this computer. Individual chat grants remain active.
- **Auto-continue** turns off ordinary automatic task-board rounds on this computer. Night shift jobs and other computers have separate controls.

Disabling automation leaves work already running in progress. Use Stop when you need to interrupt the current turn. The browser demo shows a read-only preview.
