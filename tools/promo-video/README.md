# Promo video

The scripts that record the Consilium promo video from the app's own browser demo. Nothing is
screen-captured by hand: a headless browser opens the built app, plays a scripted conversation, moves
a pointer, and every frame is saved in step with the page's clock, so a slow computer makes the same
video as a fast one.

What is on screen is the app drawing its own cards, menus and dialogs. The conversations are scripted
samples (`content.mjs`, a made-up weather-station kit called Skylark), played through the demo's
`?scene=script` hook in `src/demo.ts`. The video's end card and its YouTube description say so.

## Files

| File | What it is |
| --- | --- |
| `content.mjs` | The conversations and every card in them. `node validate.mjs` checks each card with the app's own validator. |
| `narration.json` | The spoken lines: `say` is what the voice reads, `text` is the caption, `caption` is the line under the picture. |
| `voice.py` | Reads the lines aloud with Kokoro, an open text-to-speech model, into `out/voice`. |
| `stage.html` | The frame around the app: backdrop, caption line, pointer, title cards, zoom. |
| `harness.mjs` | Opens the stage, steps the clock one frame at a time and pipes the frames to ffmpeg. |
| `scenes.mjs` | The thirteen scenes: what the pointer does while each line is spoken. |
| `music.py` | Writes the music bed as numbers. Nothing is sampled, so it is free to publish. |
| `assemble.mjs` | Fades, narration, music, the `.srt` captions and the YouTube text (`youtube.txt` is its template). |
| `thumbnail.mjs`, `thumbnail.html` | The YouTube thumbnail: a hive of eight results around the Consilium icon. Six are frames of the recorded scenes; the T. rex and the anime shot are photographed from the app's own demo conversations. |
| `readme-gif.mjs` | Cuts the first GIF in the main README (`docs/media/council-demo.gif`) from the finished video. |

## Make it

It needs Node, Playwright with Chromium, ffmpeg, and a Python with `kokoro-onnx`, `soundfile` and
`numpy`. The two Kokoro model files come from the `kokoro-onnx` project's releases.

```bash
npm run build && npx vite preview --port 4173 --host 127.0.0.1 &   # the app, as a web page
cd tools/promo-video
node validate.mjs                                                  # every card passes the app's checks
python voice.py kokoro-v1.0.onnx voices-v1.0.bin      # the narration, in the voice narration.json names
PROMO_OUT=final node scenes.mjs all                                # 2560x1440, about an hour on four cores
PROMO_PYTHON=python node assemble.mjs                              # out/Consilium-<version>-promo-1440p.mp4
node thumbnail.mjs                                                 # out/Consilium-<version>-thumbnail.jpg
node readme-gif.mjs                                                # docs/media/council-demo.gif, needs gifsicle
```

While working on a scene, `PROMO_SCALE=1 PROMO_PROBE=30 node scenes.mjs ask` plays it in about a
minute and keeps one frame a second in `out/scenes`, and prints any control the pointer could not find.
`PROMO_SCALE=2.4` records at 3840x2160. `PROMO_PACE` sets how brisk the pointer is: 1 plays every move and
pause at the length written in the scene, the default 0.62 is the tighter cut.

Everything under `out/` is generated and is not committed.
