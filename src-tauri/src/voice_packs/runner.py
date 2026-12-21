"""On-demand local synthesis using only the engine's isolated Python interpreter."""
import asyncio
import contextlib
import io
import sys
import wave


def main():
    engine, model, voice_pack, voice, language, streaming = sys.argv[1:]
    text = sys.stdin.buffer.read().decode("utf-8")
    audio = io.BytesIO()
    binary = sys.stdout.buffer
    def emit(data):
        binary.write(data)
        binary.flush()
    # Package diagnostics must never get mixed with the WAV returned to the WebView.
    with contextlib.redirect_stdout(sys.stderr):
        if engine == "kokoro":
            import numpy
            from kokoro_onnx import Kokoro

            kokoro = Kokoro(model, voice_pack)
            if streaming == "pcm":
                async def stream():
                    async for samples, rate in kokoro.create_stream(text, voice=voice, speed=1.0, lang=language):
                        if rate != 24000:
                            raise ValueError("Unexpected Kokoro sample rate")
                        emit((numpy.clip(samples, -1.0, 1.0) * 32767).astype("<i2").tobytes())
                asyncio.run(stream())
                return
            samples, rate = kokoro.create(text, voice=voice, speed=1.0, lang=language)
            pcm = (numpy.clip(samples, -1.0, 1.0) * 32767).astype("<i2")
            with wave.open(audio, "wb") as out:
                out.setnchannels(1)
                out.setsampwidth(2)
                out.setframerate(rate)
                out.writeframes(pcm.tobytes())
        elif engine == "piper":
            from piper_tts import PiperVoice

            piper = PiperVoice.load(model, use_cuda=False)
            if streaming == "pcm":
                for chunk in piper.synthesize(text):
                    if (chunk.sample_rate, chunk.sample_width, chunk.sample_channels) != (22050, 2, 1):
                        raise ValueError("Unexpected Piper PCM format")
                    emit(chunk.audio_int16_bytes)
                return
            with wave.open(audio, "wb") as out:
                piper.synthesize_wav(text, out)
        else:
            raise ValueError("Unsupported voice engine")
    sys.stdout.buffer.write(audio.getvalue())


if __name__ == "__main__":
    main()
