# Llama 3 split-model benchmark — December 5, 2026

This report closes task #17's layer-placement sweep. It compares Windows-only
inference with one, three, and six consecutive transformer layers on the Mac.
Every scored split keeps Windows GTX layers 21–32 unchanged, including the
output layer. The commands used llama.cpp b12681, the same Llama 3 8B Q4_0
blob, 128 prompt tokens, 32 generated tokens, three repetitions, four CPU
threads, and flash attention off.

## Results

| Placement | Verified assignment | Prompt tok/s | Prompt vs direct | Generation tok/s | Generation vs direct |
| --- | --- | ---: | ---: | ---: | ---: |
| Windows only | CPU 0–20; GTX 21–32 | 101.040187 ± 0.922329 | baseline | 5.737860 ± 0.301114 | baseline |
| 1 Mac layer | CPU 0–19; Mac 20; GTX 21–32 | 50.838052 ± 0.642161 | −49.7% | 5.242639 ± 0.166127 | −8.6% |
| 3 Mac layers | CPU 0–17; Mac 18–20; GTX 21–32 | 32.659708 ± 0.553600 | −67.7% | 4.877250 ± 0.305527 | −15.0% |
| 6 Mac layers | CPU 0–14; Mac 15–20; GTX 21–32 | 17.056548 ± 0.544032 | −83.1% | 4.613644 ± 0.068856 | −19.6% |

Performance worsened monotonically as more layers moved to the Mac. One remote
layer was the fastest split tested, but it still lost to Windows-only inference
for both prompt processing and generation. Whole-model host placement is the
recommended production policy for this hardware and model. The split controls
remain useful for diagnostics, not automatic placement.

These are measured throughput differences, not a causal transport claim. The
separate task #16 buffer-matched direct-versus-loopback control must finish
before attributing a particular share of the loss to RPC, buffer selection,
Ethernet, or TLS. An earlier loopback result used `CPU_REPACK` while the direct
run used `CPU_Mapped`, so it is intentionally excluded here. The first six-layer
trial is also excluded because it moved the GTX block and output layer instead
of preserving the direct baseline's assignment.

During the matched six-layer run, the Mac worker added about 708 MiB RSS, free
memory pressure remained 62%, and swap stayed at 28.75 MiB. The authenticated
connection closed normally with no RPC or Metal error. That observation rules
out acute memory exhaustion for that run; it does not by itself identify the
cause of the throughput loss.

## Reproducible runner

[`scripts/llama-split-benchmark.mjs`](../scripts/llama-split-benchmark.mjs)
defaults to plan-only mode. It validates the configuration and prints the exact
commands without starting llama.cpp:

```powershell
node scripts/llama-split-benchmark.mjs --config docs/evidence/llama3-split-benchmark-plan.windows.json
```

After confirming that no other model, game, migration, or benchmark work is
active, run the cases sequentially and retain the output directory:

```powershell
node scripts/llama-split-benchmark.mjs --config docs/evidence/llama3-split-benchmark-plan.windows.json --run --output F:\llama.cpp\split-profiling\matched-sweep
```

The checked-in plan explicitly selects `mmap`, disables repacking, and rejects
any `CPU_REPACK` buffer. For each case the runner records the exact argument
array, stdout, stderr, process receipt, and validated evidence. It rejects a
missing measurement, incorrect layer assignment, missing model buffer,
unexpected repack buffer, extra measurement row, model mismatch, thread
mismatch, reported device/split/tensor/load/flash/repack setting mismatch,
nonzero exit, or timeout. `report.json` and `report.md` contain deltas against
the single marked baseline. Generated reports describe measured throughput
only.

llama-bench omits settings that equal its compiled defaults from JSON. The
runner treats an omitted default as that exact default and still rejects a
conflicting reported value. Every case supplies `--tensor-split`; the one-device
baseline uses `1`, which is placement-neutral but nondefault, so b12681 reports
the field instead of silently omitting its zero default.

## Retained evidence

The verified source artifacts remain on MSI-AGENT47:

- Direct baseline: `F:\llama.cpp\split-profiling\direct-confirmation-bfa2e83b67df470d8b82b4584620cd63`
- One Mac layer: `F:\llama.cpp\split-profiling\split-output-local-1-b319a7ea276745339a8c2d6505437436`
- Three Mac layers: `F:\llama.cpp\split-profiling\split-output-local-3-9b1bfffc2eba479281a860faf62b5572`
- Six Mac layers: `F:\llama.cpp\split-profiling\split-output-local-6-724c889f474648b7bbf9d13dea25412e`

The Mac worker was llama.cpp b12681 at upstream commit
`d141011c25781519123be51019441cd710260cb2`, using Metal on Intel Iris Plus
Graphics 640. Windows reached it through the authenticated loopback tunnel at
`127.0.0.1:50054`; both physical adapters negotiated 1 Gbps Ethernet and the
twenty-ping samples had no loss.
