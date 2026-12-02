# App audio visualization

Windows captures rendered audio from the current Consilium process and its children through the process-loopback API. No endpoint is changed, no desktop fallback exists, and PCM remains in a bounded in-memory analysis window.

## IPC

Register an event listener before starting capture.

- `start_app_audio_visualizer()` resolves after native activation with `{ leaseId, bandCount: 24, sampleRate: 44100, source: "app-process-tree" }`.
- `stop_app_audio_visualizer({ leaseId })` resolves to a boolean. An obsolete ID returns false and cannot stop a newer lease.
- `consilium://app-audio` emits `{ leaseId, state, bands, peak, error? }`. State is `running`, `stopped`, or `error`; terminal events contain zero bands and peak. Arrays always contain 24 finite values in the range 0–1.

A newer start replaces the prior capture. Share one lease across the voice-session visualizers and filter events by lease ID. Buffer events during a pending start because a fast native error can precede its invoke response. If a component unmounts before start resolves, stop the returned lease immediately. Capture failures reject startup or emit a terminal error; unsupported platforms remain explicitly unavailable.

## Analysis and lifetime

A 4096-frame Hann window integrates independent left/right FFT power into 24 logarithmic bands from 64 Hz to 16 kHz. This preserves anti-phase stereo rather than cancelling it through a mono average. Band levels map the measured power from -72 dBFS to 0 dBFS; peak reports actual normalized PCM amplitude. Updates are capped at about 20 Hz, and idle capture becomes flat.

Starts are serialized, stop requests can interrupt activation, and generation checks discard superseded frames. App cleanup cancels and joins its owned worker. The async COM handler owns its parameters/events and never holds a Rust callback context; Rust callbacks occur only synchronously inside the native capture call.

The C++ library builds only for Windows with the existing MSVC/Windows SDK through the build-only `cc` dependency. All native sources live under `src/`, so the existing Rust and JavaScript backend-fingerprint walkers include them identically.
