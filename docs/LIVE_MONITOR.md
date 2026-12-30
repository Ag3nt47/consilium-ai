# The live monitor

A drawer (Control Room, or `?monitor=1` in the browser demo) with four things:

- who is writing, and how many characters a second. An AI that sends its answer whole has no speed;
- for each AI, the wait for its first words and for the whole answer: the middle of its last 20;
- the connectors, and how often each had to be started again;
- the linked computers, with the round trip over the last minutes.

It measures from what the window hears anyway, from the moment the window opened, and saves nothing.
It draws once a second at most and stands still in a hidden window. Escape closes it. Its left edge
sets its width with the mouse or the arrow keys, and the width is remembered.

Code: `src/features/live-monitor/`.
