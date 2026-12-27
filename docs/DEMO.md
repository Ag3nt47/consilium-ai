# The demos

Consilium has two demos that play by themselves: a T. rex for a video game, described first, and
[a short anime film](#the-anime-demo).

The first shows one job from start to finish: a council of
six AIs builds a 3D T. rex for a video game, from a blockout in boxes to a model that walks,
roars and has sound, and then the files a game engine opens. It takes a little over three
minutes.

The conversation in it is scripted, so it plays the same every time. No AI is asked anything
while it plays. The cards, their buttons and the files they save are the app itself.

## Playing it

**In the app.** Open **Settings → App and updates** and press **Play the demo**. The window
reloads and shows an opening card. Press **Start the demo**. That click is also what lets the
page make sound. **Exit demo**, the Escape key and **Back to Consilium** all close the demo and
load the app again.

**In a browser.** With the source code, run `npm run dev` and open
<http://127.0.0.1:1420/?demo=trex>. Add `&auto=1`
(<http://127.0.0.1:1420/?demo=trex&auto=1>) to start without a click. That is meant for
recording the screen: the opening card waits long enough to be read aloud and then closes by
itself, the cards have no buttons, and since nobody clicked, a browser lets the page make no
sound. In a browser there is no app behind the page, so there is nothing to go back to and no
**Back to Consilium** button.

When it ends, a closing card says where to download Consilium. **Play it again** starts over.
**Look around** closes the card and leaves the finished conversation on screen for you to try.

## What is scripted

These are written in advance, in `src/demo-trex-script.ts` and `src/demo.ts`:

- **The conversation.** Thirteen messages, always in this order:
  1. You ask for the T. rex and for every step to be shown.
  2. Claude posts the plan: eight steps, one owner each.
  3. Claude posts the concept: sizes, joints, the seven movements.
  4. Gemini posts the blockout, a model made of boxes.
  5. Grok posts the sculpt: smooth solids, each hung from the one before.
  6. Claude adds seven animations: Idle, Walk, Run, Sneak, Attack, Roar and Eat.
  7. Gemini adds the hide and an island: sand, palms, sea, a low sun.
  8. DeepSeek adds six sound effects and a music loop.
  9. ChatGPT writes the game code that drives the saved file.
  10. Llama 3 lists the files the card's buttons save.
  11. Claude closes the plan with every step done.
  12. You ask Gemini for a cartoon version.
  13. Gemini posts the same model in the cartoon look.
- **The timing.** Your two messages are typed into the message box and then arrive. Each AI is
  shown as working for a moment before its message arrives.
- **The captions** at the bottom of the screen, and the words on the opening and closing cards.
- **The task board.** Eight tasks, who took each, and after which message each is done.
- **The council and its meters.** The six names are the council's usual ones. Their usage
  meters and token counts are sample numbers.

## What is the app itself

- **Every card.** The plan, the concept, the model and the table of files are ordinary widget
  data. Each one passes the same check as a card an AI sends (`src/genui.mjs`) and is drawn by
  the same components. The model is one card posted six times, each a newer version. See
  [GENERATIVE_WIDGETS.md](GENERATIVE_WIDGETS.md).
- **Every button the demo presses.** The demo clicks the model card's own buttons, as you
  would: **Pin**, and then on the pinned card **Wireframe**, **Turn**, **Sound**, **Music** and
  the animations by name. A ring shows which button is being pressed.
- **The model.** Its movement, its surfaces, its sky and sea, its sounds and its music are made
  by the card from the numbers in the data. No picture, sound or model file is loaded.
- **The files.** The demo points at **Export glTF**, **Export OBJ**, **Export STL** and
  **Export video** but does not press them. If you press one, it saves a real file: through the
  save dialog in the app, as a download in a browser.

`tests/demo-tour.test.mjs` holds the demo to this. Every card in the script must pass the check,
and every button the demo presses must be one the model card has at that point.

## The anime demo

Press **Play the anime demo** beside the other button, or open
<http://127.0.0.1:1420/?demo=anime> (and `&auto=1`, as above; `&whole=0` with it leaves out the
finished film, for a recording that uses the exported file there). It takes about four and a half
minutes, the last 86 seconds of which are the film.

One prompt asks for a short anime film from nothing. The council plans ten steps and takes them in
front of you: the story and its beats, three characters, two sets and a boat, a storyboard in
pencil, an animatic, the acting, the look, the sound and music, an edit check, one change you ask
for, and the file. The film is one `film` card posted five times and then edited once with a
`widget-edit`, which changes a single line. See
[the film card](GENERATIVE_WIDGETS.md#the-film-card).

What is scripted and what is the app itself is the same as above: the sixteen messages, the
captions, the meters and the timing are written in advance (`src/demo-anime-script.ts`); the
cards (`src/demo-anime.ts`), their buttons, the film's picture, murmurs, effects and music, and the
files are the app's own. The story, the characters and the cards were written for this demo by an
AI working on Consilium's code, not by the six AIs named in it.

## What it does not touch

This applies to a demo inside the app. In a browser there is no app to touch.

- **Your conversations, settings and AIs.** While the demo page is open, everything the screen
  asks of the app through its `api` object is answered from built-in sample data, and the screen
  does not listen for the app's events (`IN_APP` in `src/api.ts`).
- **What the screen has stored.** Nothing in the screen's own storage is read or written while
  the demo page is open: preferences, drafts and the rest are as they were
  (`src/demo-guard.mjs`). One result is that the demo plays in the app's default look, not the
  one you chose.
- **Work in progress.** The page reloads when the demo opens and when it closes. Work the AIs
  are doing is run by the app behind the page, not by the page, so it carries on. You do not
  see it while the demo is open.

Before the page reloads, the app notes which conversation was open and what was in the message
box, so it can put them back afterwards.

## Limits

- Playing a demo inside the installed desktop app has not been tested on a real desktop yet.
  It has been played and recorded in a browser only.
- Your open conversation and unsent message are noted before the demo starts and put back when
  it closes, however long it played. The note is kept for this run of the app only: if you quit
  Consilium while the demo is showing, an unsent message is lost.
- A few panels ask the app directly and not through the `api` object. The memory list in
  Settings is one, and it is left out while the demo plays in the app. Dictation and voice are
  others: if you use them yourself while the demo page is showing, they are real.
- A skin image, a file you save and the save dialog are real during the demo, as they are
  anywhere else.
- No AI is asked anything during the demo. It shows what the app does with what AIs send. It
  does not show how any AI would answer.
