"""Read narration.json aloud, one sound file per line, with Kokoro (an open text-to-speech model).

Writes out/voice/<id>.wav and out/voice/voice.json, which holds each line's length in seconds so
the scenes can hold a shot until its line has been said. A line whose words have not changed is
not read again.

    python voice.py <kokoro-v1.0.onnx> <voices-v1.0.bin>
"""
import hashlib
import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf
from kokoro_onnx import Kokoro

here = Path(__file__).parent
out = here / "out" / "voice"
out.mkdir(parents=True, exist_ok=True)
model, voices = sys.argv[1], sys.argv[2]
voice = sys.argv[3] if len(sys.argv) > 3 else "af_heart"
speed = float(sys.argv[4]) if len(sys.argv) > 4 else 1.0

spec = json.loads((here / "narration.json").read_text())
lines = spec["lines"]
# The voice is named in narration.json: one Kokoro voice, or a blend such as {"af_heart": 0.5, "af_sarah": 0.5}.
voice = spec.get("voice", voice)
speed = float(spec.get("speed", speed))
blend = None
if isinstance(voice, dict):
    styles = np.load(voices)
    blend = sum(weight * styles[name] for name, weight in voice.items()).astype(np.float32)
index_file = out / "voice.json"
index = json.loads(index_file.read_text()) if index_file.exists() else {}
kokoro = None
for key, line in lines.items():
    digest = hashlib.sha1(f"{voice}|{speed}|{line['say']}".encode()).hexdigest()
    wav = out / f"{key}.wav"
    if index.get(key, {}).get("digest") != digest or not wav.exists():
        kokoro = kokoro or Kokoro(model, voices)
        samples, rate = kokoro.create(line["say"], voice=blend if blend is not None else voice, speed=speed, lang="en-us")
        # Trim the silence the model leaves at either end, and keep a short tail.
        loud = np.flatnonzero(np.abs(samples) > 0.01)
        if len(loud):
            samples = samples[max(0, loud[0] - int(0.03 * rate)): loud[-1] + int(0.12 * rate)]
        sf.write(wav, samples, rate)
        index[key] = {"digest": digest, "duration": round(len(samples) / rate, 3)}
        print(f"{key}: {index[key]['duration']} s")
    index[key]["text"] = line["text"]
    if "caption" in line:
        index[key]["caption"] = line["caption"]
    else:
        index[key].pop("caption", None)
index = {key: index[key] for key in lines}
index_file.write_text(json.dumps(index, indent=2))
print(f"{len(index)} lines, {sum(v['duration'] for v in index.values()):.1f} s of speech")
