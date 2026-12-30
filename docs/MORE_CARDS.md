# More kinds of card, and cards as they are written

**Decision** weighs options against criteria. You change how much each criterion matters, see the
order change, and choose; the AI gets your choice with your weights. **Heat map** shows numbers in a
coloured grid. **Network** draws things and the arrows between them. The AIs are told of these only
while the switch `more_cards` is on (Settings, Council). Such a card is drawn either way.

**Draw a card while it is being written** (`live_cards`, Settings, Appearance) shows a card growing
in the draft of an answer. The part that has arrived is closed as if it were the end and read by the
same check as a finished card, so half an item is left out until it is whole. Nothing in it can be
pressed or focused until the message is finished. Models, films, drawings, maps, diagrams and
dashboards wait for the end. It needs Live replies, and an AI that sends its answer in pieces.

`?morecards=1` in the browser demo shows an example of each and lets you watch them being written.
Code: `src/cards/{decision,heatmap,network}.*`, `src/features/more-cards/`,
`src-tauri/src/more_cards.txt`.
