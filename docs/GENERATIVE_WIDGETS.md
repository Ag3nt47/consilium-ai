# Generative widgets

An AI in a Consilium conversation can draw an interactive card in the chat by sending data, not
markup. Consilium checks the data and draws the card itself, in the app's theme.

## Three tiers

1. **Widget** (this document): a `widget` fence holding one JSON object. Checked against its type
   and drawn by Consilium. Nothing the AI sends is run or loaded.
2. **Sandboxed visual**: a `material` fence ([GENERATIVE_MATERIALS.md](GENERATIVE_MATERIALS.md)) or
   an HTML window in the Project Workspace, for a visual no widget type covers. These run in a
   sandbox with no network.
3. **Text**: a widget whose payload fails its checks, or whose drawing fails, is shown as plain
   text with the reason. It never breaks the chat.

## The envelope

````
```widget
{"widget_id":"deploy-gate","type":"approval","version":1,"title":"Deploy to staging",
 "lifecycle_state":"ready","source_run_id":"task-5034",
 "data":{"action":"Push build 0.3.91 to the staging server","risk":"medium"}}
```
````

| Field | Meaning |
| --- | --- |
| `widget_id` | A short name. Posting it again with a higher `version` replaces the card. |
| `type` | One of the types below. |
| `version` | A whole number from 1. |
| `title` | Shown in the card's header. |
| `lifecycle_state` | `loading` (a skeleton, no data needed), `partial`, `ready`, `stale` or `error` (`data.message` says why). |
| `source_run_id` | The task or run the card came from. Shown in the footer. |
| `data` | What the type needs, below. |
| `theme_override` | Optional: `app`, `light` or `dark` for a chart's or diagram's canvas. |

The limit is 128 KiB for one widget.

## Types

- **chart**: `kind` `line`, `area`, `bar` or `scatter`; up to 8 `series`, each with `points`
  (`[x, y]` pairs, up to 500) or, with `categories`, one entry in `values` per category (`null`
  is a gap). Optional `unit`, `x_label`, `y_label`. The card has a hover readout, series you can
  switch off, a palette switch, and CSV and SVG export.
- **diff**: `changes`, each with an `id`, `before` and `after`, and optionally a `heading` and a
  `note`. You accept or reject each one and send the decisions.
- **approval**: `action` and `risk` (`low`, `medium`, `high`), optionally `command`, `details`,
  `blast_radius` and `rollback`. The answer goes to the AI as a message. It does not approve a
  command: a command the AI then runs still follows your Auto-run setting.
- **tree**: `nodes`, each with an `id`, a `label`, and optionally `parent`, `owner`, `status`
  (`queued`, `running`, `paused`, `blocked`, `failed`, `done`) and `note`. Running nodes offer
  Pause, paused ones Resume, failed and blocked ones Retry.
- **diagram**: Mermaid source in `code`, with an optional `caption`.
- **model**: a 3D object built from up to 400 `parts`, each a `shape` placed and turned in
  space. Parts can hang from each other, and the model can have animations, sounds and music.
  You can turn and zoom it, play it, and save it as STL, OBJ, glTF, WAV or a video. An AI
  cannot make the card load a file or an address: the object is only what its parts say. See
  [The model card](#the-model-card).
- **map**: `latitude`, `longitude`, optionally `zoom` (1 to 19) and a `label`. The card shows
  the location offline. **Load live map** and **Open in browser** share the coordinates with
  OpenStreetMap. In the desktop app, live maps and link materials open in the current conversation’s
  Project Workspace. Close the pane to unload it. In the browser demo, **Unload map** removes
  the embedded view. A revised card starts offline.
- **table**: up to 12 `columns` and 300 `rows`, with an optional `caption`. Click a column to
  sort by it. Exports as CSV.
- **kanban**: up to 8 `columns`, each with an `id`, a `title` and `cards` (`id`, `title`,
  optionally `owner`, `note`, `tag`). You can ask for a card to move to another column.
- **timeline**: `items`, each with an `id`, a `label`, a `start` and optionally an `end`
  (`YYYY-MM-DD`), an `owner`, a `status` and `milestone`.
- **matrix**: a grid of results. `columns`, and `rows` with a `label` and one cell per column:
  `pass`, `fail`, `warn`, `skip`, `running` or `none`, or `{ "state", "text" }`.
- **stats**: up to 24 `items` with a `label` and a `value`, optionally a `unit`, a `percent`
  (drawn as a meter), a `state` (`ok`, `warn`, `bad`) and a `note`.
- **poll**: a `question` and up to 12 `options` (`id`, `label`, optional `note`); `multiple`
  lets you pick more than one. Sent once.
- **form**: up to 16 `fields` (`id`, `label`, `kind` of `text`, `textarea`, `number`, `select`
  or `checkbox`, optionally `options`, `value`, `placeholder`, `required`). Sent once, as a chat
  message, so a form whose field asks for a password, key or other secret is refused.
- **steps**: `steps`, each with an `id`, a `title`, a `state` (`done`, `doing`, `todo`,
  `failed`, `skipped`) and optionally the `command` that ran, its `output` and `seconds`.
- **dashboard**: a grid of up to 12 other cards of the same conversation, each named by its
  `widget_id`. It holds no card data of its own. See [A dashboard of cards](#a-dashboard-of-cards).

- **film**: up to 40 `shots`, each a set, the characters in it, a camera, and what is said and
  heard. The characters and sets are model cards of the same conversation. You can play it, step
  through it, see it as a storyboard, and save it as one video with sound. See
  [The film card](#the-film-card).
- **drawings**: hand-drawn characters, places and lettering, with a colour palette, parts that
  move and cels to swap.
- **anime**: a hand-drawn film played from those sheets, with voices you recorded. See
  [Drawings and the anime card](#drawings-and-the-anime-card).

That is nineteen types: sixteen that hold data, the dashboard, which arranges cards, the film, which is made of model cards, and the anime card, which is played from drawings.

## The model card

A model is a list of `parts`. Each part is one solid with a point of its own, placed at a
`position` and turned by a `rotation`. Both are `[x, y, z]`, Y is up, and rotations are in
degrees. One widget is still at most 128 KiB, whatever it holds.

Nothing an AI sends makes the card load anything. A surface pattern is drawn by Consilium from
the pattern's name and two colours. A sound is made by Consilium from numbers. No field of a
model holds a file or an address, and one that is sent anyway is dropped. The only file the card
reads is a picture you pick yourself with **Skin image**, described below.

````
```widget
{"widget_id":"leg","type":"model","version":1,"title":"A leg that walks",
 "lifecycle_state":"ready","source_run_id":"task-7",
 "data":{"units":"m","ground":true,
  "parts":[
   {"id":"thigh","name":"Thigh","shape":"capsule","radius":0.12,"height":0.5,
    "position":[0,1,0],"offset":[0,-0.25,0],"color":"#4a7a3a","pattern":"scales","color2":"#2c4a22"},
   {"id":"shin","parent":"thigh","name":"Shin","shape":"loft",
    "path":[[0,0,0,0.1],[0,-0.25,0.02,0.08],[0,-0.5,0,0.05,0.07]],
    "position":[0,-0.5,0],"color":"#4a7a3a"}],
  "animations":[{"id":"walk","name":"Walk","duration":1,
    "tracks":[{"part":"thigh","rotation":[[0,-25,0,0],[0.5,25,0,0],[1,-25,0,0]]},
              {"part":"shin","rotation":[[0,0,0,0],[0.25,40,0,0],[0.5,0,0,0]]}],
    "events":[{"at":0.5,"sound":"step"}]}],
  "sounds":[{"id":"step","name":"Step","layers":[
    {"wave":"noise","from":300,"to":80,"length":0.2,"filter":{"type":"lowpass","from":900,"to":200}}]}],
  "music":{"tempo":100,"tracks":[
    {"wave":"square","notes":[[0,"E2",1],[1,"G2",1],[2,"A2",2]]},
    {"wave":"kick","notes":[0,2]}]}}}
```
````

### Parts

| Field | Meaning |
| --- | --- |
| `shape` | One of the shapes below, with its sizes. |
| `name` | A label for the part. |
| `id` | A short name another part or an animation can point at. Each id is used once. A part without one is given `part-1`, `part-2` and so on, by its place in the list. |
| `parent` | The `id` of the part this one hangs from. Its `position` and `rotation` are then measured from the parent, and it moves when the parent moves. No part hangs from itself, directly or through others, and a chain of parents is at most 24 long. |
| `offset` | Moves the solid away from the part's point, which is where the part turns. A leg's point is its hip, and the offset puts the solid below it. |
| `scale` | Stretches the solid along x, y and z, each from 0.01 to 100. Parts hanging from it are not stretched. |
| `color` | `#rrggbb`. Anything else is dropped, and the part takes a colour from a fixed list. |
| `pattern` | `stripes`, `spots` or `checker`: a simple picture drawn in `color2` over `color`. Or `hide`, `scales` or `noise`: a grown surface, where `color` is shaded towards `color2` in soft blotches and fine relief catches the light. `hide` and `scales` are both scaled skin; a `hide` is also darker along the back and paler underneath, which follows the back and the underside of a loft. `noise` is the grain of sand, rock or bark. On a `lathe` or a `cone`, `hide` and `noise` are laid flat as seen from above, so ground turned on a lathe shows no rings. `color2` is `#rrggbb`, and a dark colour when left out. `pattern_scale` (0.1 to 50, and 4 when left out) is how many times a simple picture repeats across the surface; on a grown surface it is how fine the relief is. |
| `roughness`, `metalness` | Each 0 to 1: from glossy to matte, and from plain to metal. |
| `glow`, `opacity` | `glow: true` is a part that shines by itself: a lamp, a star. `opacity` (0.02 to 1) lets light through: glass, a beam. |
| `face` | A drawn face on the front (+Z) of this part, usually a head. See [The anime look and faces](#the-anime-look-and-faces). |
| `scenery` | `true` marks the part as the world around the model: a rock, a tree. It is drawn. It is left out of the triangle count, of the framing of the view and of saved files. A `lathe` marked as scenery (the ground, a hill) takes shadows and casts none. A model that is all scenery is a set, and is counted and saved as itself. |

Shapes: `box` (`size` as `[width, height, depth]`), `sphere` (`radius`), `cylinder` (`radius`,
`height`, and optionally `radius_top`), `cone` and `capsule` (`radius`, `height`), `torus`
(`radius`, `tube`), `lathe` (a `profile` of 2 to 64 `[radius, y]` points spun about the Y axis:
a tire, a bottle), `extrude` (an `outline` of 3 to 128 `[x, y]` points with a `depth`: a plate,
a bracket) and `loft` (a `path` of 2 to 24 points joined by one smooth skin with rounded ends:
a body, a neck, a tail). A loft point is `[x, y, z, radius]` for a round section, or
`[x, y, z, wide, tall]` for an oval one. `side` (`[x, y, z]`) says which way an oval loft is
wide, for a lock of hair or a ribbon. `level: true` keeps every section flat, one above the
other: a head, a coat, a cliff.

### The whole model

| Field | Meaning |
| --- | --- |
| `units` | A label for the numbers, such as `mm`. |
| `note` | A line shown under the model. |
| `detail` | `low`, `medium` or `high` (the default): how many flat faces a round solid is made of. |
| `shading` | `smooth` (the default) or `flat`, which shows each face. |
| `ground` | `true` draws a grid under the model. |
| `style` | `realistic` (the default), `cartoon` (flat bands of light and a dark outline) or `anime` (see below). The card's Cartoon button, called Anime on an anime model, switches the drawn look on and off. |
| `scene` | The world around the model. `sky` is two colours, `[top, horizon]`; it also lights the model and shows in what is glossy. `sun` is `[x, y, z]`, the direction from the model to the sun. `shadows` are cast unless it is `false`. `water` is `{ "level", "color" }`: a flat sea at that height. `haze` (0 to 1) fades the distance into the horizon colour, or into the colour the card is drawn on when there is no sky. `light` (0.2 to 3, and 1 when left out) is how bright it is. `sun_color` and `shade` are the colours of what the sun reaches and what it does not. `stars` (0 to 1) fills the sky with them, and `disc: false` hides the sun itself. |
| `camera` | `{ "from", "to" }`, each `[x, y, z]`: where the model is first seen from, and the point looked at. Without it the view is framed on the model. |

### The anime look and faces

`style: "anime"` draws a model with one hard edge between light and shade, thin ink lines of
one width on screen, and a gloss only where the light falls. `sun_color` and `shade` in the
scene set the two tones of everything, so a lamp-lit room and a storm can be the same set.

A part with a `face` has eyes, brows and a mouth drawn on its front, the side at +Z:
`{ "eyes", "glint", "brows", "lines", "blush" }` are colours, `shape` is `round`, `soft`, `sharp`
or `bead`, `freckles` is `true` or `false`, and `size`, `gap`, `height`, `mouth` and `brow` place
and size the features. A face can be `neutral`, `gentle`, `happy`, `joy`, `sad`, `crying`,
`worried`, `afraid`, `surprised`, `determined`, `angry`, `awe` or `calm`. It blinks by itself. A
model has at most 4 faces.

### Animations

A model has up to 12 `animations`. Each has an `id`, optionally a `name`, a `duration` from 0.1
to 30 seconds, and `loop` (it repeats unless `loop` is `false`).

Its `tracks` (up to 80) say what moves, one track for each part. A track names a `part` by its
id and gives `rotation` keys, `position` keys, `scale` keys, or several of them. A key is `[seconds, x, y, z]`. A track
holds up to 40 keys of each kind, in order of time and inside the duration. While the animation
plays, the keys take the place of the part's own `rotation` or `position`, and the part moves
evenly from one key to the next, or softly out of one and into the next when the animation
has `ease: true`. A part that hangs from a moving part moves with it.

Its `events` (up to 24) play sounds: `{ "at", "sound" }` plays the sound with that id that many
seconds into the animation, and again each time a looping animation comes round.

An animation that moves a part the model does not have, plays a sound it does not have, or has
more than 24 events is refused with the rest of the widget.

### Sounds and music

A model has up to 16 `sounds`. Each has an `id`, optionally a `name`, and 1 to 4 `layers` that
play together. A sound lasts at most 8 seconds.

| Layer field | Meaning |
| --- | --- |
| `wave` | `sine`, `square`, `sawtooth`, `triangle` or `noise`. |
| `from`, `to` | The pitch in hertz (20 to 12,000) at the start and at the end; the pitch slides between them. For `noise` they set how fast the noise is played, where 440 is unchanged. |
| `start`, `length` | When the layer begins within the sound (0 to 6 seconds) and how long it lasts (0.02 to 6 seconds). |
| `volume` | 0 to 1. |
| `attack`, `release` | The seconds it takes to fade in and to fade out. |
| `filter` | `{ "type", "from", "to" }` with type `lowpass`, `highpass` or `bandpass`, and a frequency in hertz that slides from one value to the other. |
| `vibrato` | `{ "rate", "depth" }`: the pitch wavers `rate` times a second by `depth` hertz. Not for `noise`. |

`music` is one loop: a `tempo` from 40 to 240 beats a minute, optionally a `name`, a `volume`
and the loop's length in `beats`, and 1 to 6 `tracks`. `echo` (0 to 1) puts it in a room. A loop lasts at most two minutes. A track
has a `wave` (`sine`, `square`, `sawtooth` or `triangle`), optionally a `volume`, an `attack` and a `release` in seconds, and `pluck: true` to die away
like a struck string, and up to 256
`notes`, each `[beat, note, beats]`: when it starts, which note, and how long it is held. A note
is written `E2`, `F#3` or `Bb1`, or as a MIDI number from 0 to 127. A drum track has the wave
`kick`, `snare` or `hat`, and its notes are only the beats the drum is hit on.

### On the card

Drag to turn the model and scroll to zoom. Under it:

- one button for each animation, **Rest** (the model as it was built), **Play**/**Pause** and
  **Speed** (0.25× to 2×). The first animation plays when the card is drawn;
- one button for each expression, when a part has a face;
- **Wireframe** (the triangles the model is made of), **Cartoon** and **Turn** (the model turns
  slowly);
- **Sound**, which plays each animation's sounds as it moves, and **Music**, when the model has
  them. Both are off until you switch them on. Switching Music off stops the music at once; a
  sound effect that is playing finishes. A card pinned beside the chat keeps both switches when
  a newer version of it arrives, for as long as the app is open;
- the number of triangles, parts and animations;
- **Sounds**, a list of every sound and the music, each with a button to play it and
  **Save WAV**;
- **Skin image**, when the model has a part with a `pattern` that is not scenery. You pick a
  picture (PNG, JPEG or WebP) from your own computer, and it is wrapped over those parts in place
  of their pattern's colours, in the cartoon look too. **Remove skin image** puts the drawn
  pattern back.

An AI cannot name, send or fetch a skin image: the widget's data still holds no file and no
address. The picture is read from the file you chose, drawn at no more than 2,048 pixels on its
longer side, and kept in memory for that card only. It is not sent to any AI and not saved with
the conversation, but it is part of a glTF file or a video exported while it is on.

Every model card on the page plays through one sound output, so a conversation with many cards
opens one, not one each.

### Saving a model

| Button | What is saved |
| --- | --- |
| Export STL, Export OBJ | The model's solids, for a 3D printer, a CAD program or a 3D editor. |
| Export glTF | The parts with their parent links, their surfaces and every animation, as glTF 2.0 text. Game engines and 3D editors open it. |
| Save WAV | One sound, or one loop of the music: 16-bit stereo at 44.1 kHz. |
| Export video | Every animation in turn, with its sounds and the music, at 720p, 1080p or 4K and 30 frames a second. Shown when the model has an animation. |

STL, OBJ and glTF hold the model at rest, in its plain surfaces: not the scenery, not the sky or
the sea, and not the cartoon outline. Sounds and music are not part of a glTF file.

In the app, a file is saved where you choose in the system's save dialog. It is written whole
or not at all, and never over a symbolic link. A file whose name ends in `.svg`, `.html`, `.md`,
`.json` or `.txt` is text and is saved the way the app saves a material, up to 512 KiB: a chart
saved as SVG goes this way. Everything else is saved as bytes. The app saves bytes only as
`.stl`, `.obj`, `.gltf`, `.glb`, `.csv`, `.png`, `.wav`, `.webm` or `.mp4`, and up to 1 GiB. In
a browser, the file is downloaded.

A video shows a looping animation for whole turns of it (about four seconds, or one turn when
a turn is longer), and one that plays once from its start to its end. The whole video is at
most 90 seconds: each animation gets at most an equal share of that, so a long one is cut.
Where the browser engine can encode video by itself (WebCodecs), each frame is drawn and encoded in its
own time and the sound is rendered beside it, so the result does not depend on how fast the
computer draws. It is then an MP4 file (H.264), or WebM where the engine has no H.264 encoder. Otherwise the card is recorded live while the
animations play, which is only as smooth as the computer can draw at that size; the file is
then WebM or MP4, whichever the engine records.

In the app the video is written to disk while it is made and moved to its place when you save it, so
its size does not matter to the window. If you cancel, it is kept until you close the card. If it
flashes more than three times in one second, the card says so and at what time. That is measured
from brightness alone: it is a help, not a certified test.

## The film card

A film is an ordered list of `shots`. The people and places in them are ordinary model cards of
the same conversation, named by `widget_id`, so a character is designed, checked and changed as a
card of its own and the film always shows its newest version. Like every other card it is data:
nothing in it is code, a file or an address.

````
```widget
{"widget_id":"short","type":"film","version":1,"title":"Hello","lifecycle_state":"ready",
 "source_run_id":"task-9",
 "data":{"style":"anime",
  "cast":[{"id":"mia","widget":"mia-model","name":"Mia","color":"#ffc95a","voice":300},
          {"id":"beach","widget":"beach-model"}],
  "shots":[{"id":"s1","title":"She arrives","seconds":4,"set":"beach",
    "actors":[{"who":"mia","at":[[0,0,0,-4],[2,0,0,0]],
      "acts":[{"play":"walk","face":"happy"},{"at":2,"play":"stand","face":"awe","look":[0,0.4]}]}],
    "camera":{"from":[[0,1,1,4],[4,0.6,1,3]],"to":[0,1,0],"zoom":35},"cut":"dissolve",
    "say":[{"at":2.2,"who":"mia","text":"Oh. Look at that."}],
    "effects":[{"kind":"sparkles","at":2}],"sounds":[{"at":2,"sound":"chime"}]}],
  "sounds":[{"id":"chime","layers":[{"wave":"sine","from":880,"to":880,"length":0.8}]}]}}
```
````

| Field | Meaning |
| --- | --- |
| `cast` | Up to 12 members: an `id`, the `widget` it is drawn from, and optionally a `name`, a `color` for its name in the subtitles, and a `voice`, a pitch from 60 to 1,200 hertz. |
| `shots` | Up to 40, each 0.3 to 30 `seconds` long, and 180 seconds in all. |
| `sketch` | `true` draws the whole film as a pencil sketch, to judge the shots and the timing first. |
| `style` | `anime` (the default), `cartoon` or `realistic`, for everyone in it. |
| `twos` | `false` moves the characters thirty times a second. Otherwise they are redrawn fifteen times a second, as in much hand-drawn animation, while the camera stays smooth. |
| `glow` | 0 to 1: how much bright things bloom. |
| `sounds`, `music` | Written as a model's. The music may be one piece as long as the film. |

In a shot:

| Field | Meaning |
| --- | --- |
| `set` | The cast member it is set in. `scene` changes that set's surroundings for this shot only, and `light` its brightness. |
| `actors` | Up to 8. `who`, `at` (where it stands), `turn` and `tilt` in degrees, `size`, and `glow` (0 to 2: how brightly its glowing parts shine; below 0.5 they throw a shadow like any other part). `on` as `{ "who", "part" }` puts it in another actor's hand. |
| `acts` | Up to 16 for each actor, in order: from second `at` it plays the animation `play` of its model, has the expression `face` and looks towards `look` (`[right, up]`, each -1 to 1). |
| `camera` | `from` and `to` as positions, `zoom` (5 to 120 degrees, small is close), `roll` and `shake`. |
| `cut` | How the shot begins: `cut`, `dissolve`, `black`, `white` or `wipe`, over `cut_seconds`. |
| `say` | Up to 8 lines: `text`, `who`, when, how long, and `as` a `subtitle`, `bubble`, `title` or `caption`. The speaker's mouth follows the vowels of the words. |
| `effects` | Up to 8: `speed`, `focus`, `impact`, `flash`, `petals`, `snow`, `rain`, `sparkles` or `fade`. |
| `sounds` | Up to 16: which sound, when, and how loud. |

Whatever can move takes keys in place of one value: `[[seconds, …], …]`, in order and counted
from the start of the shot. That is an actor's `at`, `turn`, `size` and `glow`, the camera's
`from`, `to`, `zoom` and `roll`, and the shot's `light`.

A character with a `voice` murmurs its lines: a tone at that pitch with the vowels of the words,
made by Consilium. It is not speech, and no voice is recorded or imitated.

Under the picture: the shots as a strip, **Play** and a time line, **Storyboard** (a still of
every shot, with its note), **Sketch**, **Words** and **Sound**. **Export video** saves the whole
film as it is shown at that moment, sketch or finished, with or without words, as one video with
its sound at 720p, 1080p or 4K. **Export frame** saves the moment you stopped at as a PNG. How
a video is made is described under [Saving a model](#saving-a-model); the 90-second limit there
is for a model's animations, not for a film.

A cast member whose card is missing, broken or not a model is left out of the picture, and the
card says which one and why. A film needs one graphics context, however many cards are in it.

## Drawings and the anime card

A hand-drawn film is made of two kinds of card. A `drawings` card is a sheet of art: a `palette`
of named colours and up to 40 `drawings`, each made of parts that can be joined, swayed or swapped
for another cel. An `anime` card plays up to 16 such sheets, shot by shot, on a flat stage of
1920 by 1080. Both are data: a path may only move, draw lines and draw curves, and a shape has
colours, a line width and an opacity. Nothing in them is code, a file or an address.

````
```widget
{"widget_id":"mia-art","type":"drawings","version":1,"title":"Mia","lifecycle_state":"ready",
 "source_run_id":"task-9",
 "data":{"palette":{"skin":"#fbe0cd","ink":"#2a2140"},
  "drawings":[{"id":"bust","box":[0,0,400,400],"origin":[200,200],
   "parts":[{"id":"head","shapes":[{"d":"M100 200C100 80 300 80 300 200C300 330 100 330 100 200Z","fill":"skin","ink":"ink","width":6}]},
            {"id":"mouth","parent":"head","shows":"shut","cels":{
              "shut":[{"d":"M170 260L230 260","ink":"ink","width":5}],
              "small":[{"d":"M175 255L225 255L200 275Z","fill":"ink"}],
              "wide":[{"d":"M165 250L235 250L200 300Z","fill":"ink"}]}}]}]}}
```

```widget
{"widget_id":"hello","type":"anime","version":1,"title":"Hello","lifecycle_state":"ready",
 "source_run_id":"task-9",
 "data":{"sheets":[{"id":"mia","widget":"mia-art"}],
  "shots":[{"id":"s1","title":"She says hello","seconds":2,
   "layers":[{"id":"mia","sheet":"mia","drawing":"bust","keys":[[0,960,600,1.5]],
     "talk":{"part":"mouth","cels":["shut","small","wide"]}}],
   "say":[{"id":"m01","at":0.3,"seconds":1.2,"by":"mia","text":"Hello.","subtitle":"Hello."}]}]}}
```
````

| In a shot | Meaning |
| --- | --- |
| `layers` | Up to 24, drawn in order. `keys` are `[seconds, x, y, size, turn, alpha, stretch]`; `cels` changes a part's drawing at a time; `moves` turns or shifts one part; `blink` and `talk` work by themselves. `depth` says how far a layer follows the camera, and `over` draws it above the effects. |
| `camera` | `keys` of `[seconds, x, y, zoom, tilt]`, and `shake` as `[from, seconds, amount]`. |
| `say` | Up to 8 lines: an `id` of its own, when, how long, who says it, the `text`, and a `subtitle`. |
| `effects`, `sounds` | The same kinds as a film card's. |

`timing` is `even`, `soft`, `out`, `in`, `hold` or `pop`. Characters move on twos and the camera on
every frame. `songs` are written as a model's music and placed by `music` with `from`, `to` and
`volume`. A film may have 80 shots and last 300 seconds.

**Voices.** Consilium makes no speech for this card, not even a murmur. **Voices…** asks for
recordings and matches each file to the line it is named after: `m01.wav` is line `m01`. The mouth
follows how loud the recording is, and the music steps back while someone speaks. The files stay
on this computer, are not copied, and are forgotten when the app closes.

**Storyboard**, **Pencil** (the drawings without colour), **Words**, **Sound**, **Export video**
and **Export frame** work as they do for a film. A sheet that is missing or broken is left out of
the picture, and the card says which one and why.

## A dashboard of cards

A dashboard is a layout. Each of its `items` names another card in the same conversation by
that card's `widget_id`, and the dashboard draws the newest version of each one in a grid:

````
```widget
{"widget_id":"overview","type":"dashboard","version":1,"title":"Service overview",
 "lifecycle_state":"ready","source_run_id":"task-9",
 "data":{"columns":2,"note":"The last hour.",
  "items":[{"widget":"latency","span":2},{"widget":"errors"},{"widget":"todo","height":"tall"}]}}
```
````

An AI writes each card as usual, then arranges them. The dashboard never holds a card's data,
so a `widget-edit` to `latency` shows in the dashboard at once and nothing is sent again.

| Field | Meaning |
| --- | --- |
| `columns` | 1 to 4. 2 when left out. |
| `items` | 1 to 12 items, each `{ "widget", "span", "height" }`, or only the `widget_id` as text. No card is named twice. |
| `widget` | The `widget_id` of the card the cell shows. |
| `span` | How many columns the cell is wide: 1 (the default) up to `columns`. |
| `height` | `auto` (the default: as tall as the card), `short` (200 px), `medium` (320 px) or `tall` (480 px). In a set height, what does not fit scrolls inside the cell. |
| `note` | One line shown above the grid. |

Refused, with a sentence saying why, like any card that fails its check: more than 4 columns or
12 items, a `span` wider than the columns, a `height` that is not one of the four, a card named
twice, a dashboard that names itself, and an item that carries a card (`type`, `data`, `items`,
`title`, `version` or `lifecycle_state`) instead of naming one. So no dashboard can be written
inside a dashboard. A dashboard that names another dashboard by its id passes the check, because
the check sees one card at a time; that cell is then never drawn, and says so.

What a cell shows:

- **The card, compact.** It is drawn by the same code as in the chat: a chart shows its values
  under the pointer, a table sorts, a vote can be sent, a form filled in. It keeps its type, its
  title, a badge such as **Out of date**, and who drew it and at which version. It has no
  **Pin**, no **Show on HUD**, no collapse arrow, no export buttons and no **Source**: those are
  on the card itself, in the chat. A chart in a cell is drawn at the cell's width, with fewer
  axis labels, so it stays readable in a narrow one.
- **A sentence, when there is nothing to draw.** No card of that name is in the newest 400
  messages; or the card was written and did not pass its check (the reason is given); or it is a
  dashboard. Only that cell is affected. When the card arrives or is corrected, the cell fills in.
- **One 3D card at a time.** Each model or film view is a WebGL context, and a browser allows only a
  few. A dashboard draws the first model it names, and only while that cell is in view, as every
  model card does; a film counts as one. Any other such cell has a **Draw this one** button, which moves the view
  to it.

**The cards still appear in the chat as themselves.** A dashboard does not hide or move them:
it is a second place to see them. An action taken in a cell is that card's own action. It goes
through the same checks, is sent to the AI that drew *that card* (not the one that drew the
dashboard) as the same `WIDGET-ACTION:` line naming that card's `widget_id` and version, and the
card in the chat then shows the answer as well. A dashboard sends nothing of its own except
`request_change`, from the box under it when it is pinned.

A dashboard is most useful pinned beside the chat. Its columns follow the room it has there,
not the window: four columns become two when the dashboard is narrower than 960 px, three become
two under 720 px, and under 480 px there is one. A cell never spans more columns than are shown.

It is not carried to the Aurelia HUD (Aurelia has no such window); each card in it can be.

Checked in a browser, in the demo conversation (`?scene=cards`): dashboards of 1, 2, 3 and 4
columns pinned beside the chat in windows 1920, 1440, 1180 and 900 px wide; a vote sent from a
cell and shown as answered on the card in the chat; an edit to a card changing its cell; the
three sentences for an empty cell; two models with one drawn. Not checked: inside the installed
app, and with an AI writing a dashboard unprompted.

## Changing a card without writing it out again

A large card is expensive to send twice: a 3D model can be tens of thousands of characters, and
changing one colour used to mean posting all of it again. An AI can post a `widget-edit` fence
instead. It names the card, gives the next version, and says only what is different:

````
```widget-edit
{
  "widget_id": "trex",
  "version": 7,
  "remove": ["data.parts[id=horn]"],
  "set": {
    "title": "T. rex, green",
    "data.parts[id=tail].color": "#5d7a3a",
    "data.parts[+]": { "id": "spike", "parent": "tail", "shape": "cone", "radius": 0.2, "height": 0.6 }
  }
}
```
````

- A path starts at `title`, `lifecycle_state`, `theme_override`, `source_run_id` or `data`, and
  goes on by keys (`data.columns`), places in a list (`[2]`), list items by their `id`
  (`[id=tail]`), and a final `[+]` to add at the end of a list. A card's `widget_id` and `type`
  are what it is and cannot be edited.
- Removals are applied first, in the order written, then each `set`. At most 64 changes in one
  edit; past that, write the card out.
- The edit changes the newest earlier version of that card in the conversation, by any AI. The
  version it gives must be higher.
- What the edit makes is then a card like any other: it goes through the same check, whole, so
  an edit can do nothing a card written out could not. The **Source** under the card shows the
  whole card the edit made.
- An edit that cannot be applied is shown as text with the reason: the card it names is not in
  the newest 400 messages, a path leads nowhere, or the result is not a valid card. It makes no
  version, so the next edit still changes the last good one.

Measured in a test: recolouring one part of a 120-part model is an edit of under a fiftieth of
the model's size. Checked in a browser: an edit posted into a conversation replaced the pinned
card with the new version, and a bad one was shown as text with its reason. Not checked: an AI
writing one unprompted.

## Beside the chat

A card that arrives is pinned beside the chat: it takes the larger share of the chat column and
stays put, while the conversation continues in a narrower, smaller column to its right (above
and below instead, when the workspace is open or the window is narrow). Its down arrow sends it
back to its message and gives the chat its full width again. There it is minimized: resting the
pointer on it opens it, and clicking its arrow keeps it open. **Pin** on any card puts it
beside the chat again. A newer version of the pinned card replaces it there; a different card
never pushes it out.

Under a pinned card is a box to ask for a change in your own words ("add a river", "make the
tread deeper"). It goes to the AIs you are asking in the message box, and any of them may answer
by posting the card again with a higher version, or a `widget-edit` naming only what changed, including for a card another AI made. That is how
a model, a 3D scene or a board is built up by you and the council together.

In the Netrunner theme a card arrives like a command box does: the box first, then its title
typed out, then its contents filling in, with chart lines drawing themselves.

## Actions

A click never changes anything by itself. An answer is a message in the card’s original
conversation. Only the AI that posted the card is asked to respond. As with other messages,
the answer stays in the chat history and can sync to linked computers. The recipient records
the original message and AI. A linked AI also has its computer’s node ID and qualified handle.
If the AI is unavailable or the card has changed, the card explains why the reply stopped.
An explicit **Ask for a change** still goes to the AIs selected in the message box.

```
WIDGET-ACTION: {"action":"approve_once","payload":{},"version":1,"widget_id":"deploy-gate","recipient":{"agent":"gpt","event":"e1","handle":"@gpt","node":""}}
```

| Type | Actions |
| --- | --- |
| approval | `approve_once`, `approve_session`, `reject` |
| diff | `apply_changes` with `accepted` and `rejected` change ids |
| tree | `pause_task`, `resume_task`, `retry_task` with a `node` id |
| kanban | `move_card` with a `card` id and the column id in `to` |
| poll | `vote` with the chosen `options` |
| form | `submit` with the field `values` |
| steps | `retry_step` with a `step` id |
| every type | `request_change` with your own words in `text` |

Consilium refuses an action the card's type does not list, an action on a card that a newer
version has replaced, a second answer to an approval or a diff, and a repeat of an action already
sent. What was sent is read back from the conversation, so this holds after a restart and on a
linked computer.

## On the Aurelia HUD

While Aurelia is running on this computer, a card has a **Show on HUD** button, in its message
and when it is pinned. It opens the card as a window on the Aurelia HUD. Aurelia draws it;
Consilium sends what the card means and draws nothing there. Nothing changes in how an AI
writes a card, and no card goes to the HUD by itself.

- **What goes:** chart, table, stats, steps, kanban, tree, matrix, poll, form, diff and
  approval as windows of the same name, a timeline as Aurelia's `schedule`, and a map as one
  pin. **What does not:** a diagram and a model (the HUD has nothing to draw them with), a
  dashboard (it is a layout; each card in it can go by itself), a card that is still loading or
  that failed, and a light or dark choice made on the card.
- **A newer version** of a card on the HUD, written out or made by a `widget-edit`, changes
  the window where it stands, until the window is closed there or folds away.
- **What comes back:** a vote, a filled form, a reviewed diff and an approval's answer. Each is
  sent as the same `WIDGET-ACTION:` line a click on the card here sends, after the same checks,
  so everything under **Actions** holds for it: a replaced version takes no answer, an
  approval or a diff is answered once, and a form that asks for a secret never exists as a
  card. An approval answered on the HUD approves and runs nothing; it is your reply to the AI.
  The other actions are given on the card in the chat.
- **Not verified:** inside the installed app with Aurelia on a real desktop. It was run
  against Aurelia's real HUD drawn without a display.

The details, the limits and what Aurelia may refuse are in `docs/AURELIA_SCENES.md`, under
**Cards on the HUD**.

## Theme

The card's frame (border, header, badges, buttons, footer) uses the app's theme. A chart's or
diagram's canvas follows the theme too, and its palette button switches it to a fixed light or
dark palette for a preview or an export.

The Project Workspace is the other way round: what it shows keeps its own colours. The Preview
button in the workspace's header chooses which palette a page that has both a light and a dark
one uses there: Native (this computer's setting), App theme, Light or Dark.

## Adding a type

A type is one entry in `WIDGET_TYPES` in `src/genui.mjs` (a check that tidies and bounds its
data, the actions it may send, and how it says itself as text), a component in
`src/WidgetCard.tsx`, a line in the AI guidance in `src-tauri/src/prompt.rs`, and tests in
`tests/genui.test.mjs`, including payloads that must fall back to text. The guidance is sent
with every request, so that test also holds its length: a new type raises the limit by what its
line adds, and says so. A type Aurelia has a window for is added to `src/card-scene.mjs` when
Aurelia's own translation has it, never before.
