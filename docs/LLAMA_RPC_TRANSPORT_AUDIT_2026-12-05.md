# llama.cpp RPC transport audit — 2026-12-05

This addendum separates the measured cost of llama.cpp's RPC boundary from the
physical Windows–Mac network path. It covers build b12681 only. The
[machine-readable evidence](evidence/llama3-rpc-loopback-control.windows.json)
retains the validated settings, allocations, measurements, and local artifact
directories.

## Result

The buffer-matched Windows-local control reached the same GTX 1060 directly and
through a loopback RPC worker. Both cases used Llama 3 8B Q4_0, three
repetitions, four threads, 12 GPU layers, mmap loading, disabled repacking,
disabled flash attention, and split mode `none`. Both assigned CPU layers 0–20
and GTX layers 21–32, including output. The CPU and accelerator model-buffer
totals matched within 0.02 MiB.

| Path to the GTX 1060 | Prompt 128 tok/s | Generation 32 tok/s |
| --- | ---: | ---: |
| Direct Vulkan0 | 102.213469 ± 1.413217 | 5.836124 ± 0.116121 |
| RPC0 over Windows loopback | 10.026 ± 0.478 | 4.755 ± 0.542 |
| Change through RPC | **−90.19%** | **−18.52%** |

This control did not use Ethernet, TLS, the Mac, or a cross-host route. It
therefore shows that those components are not required for the dominant
observed slowdown. It does **not** prove that the physical path is free, nor
does it assign a percentage to any one internal RPC mechanism.

The result supersedes an earlier loopback comparison that allowed the RPC case
to use `CPU_REPACK` while the direct case used `CPU_Mapped`. The new pair forced
`--repack 0 --load-mode mmap`, rejected `CPU_REPACK`, and reran both sides.

## Physical-path health

The physical split trials used the authenticated tunnel over Ethernet. A Mac
route check at `2026-12-05T07:17:07Z` selected the USB Ethernet interface, which
was negotiated at `1000baseT` full-duplex with MTU 1500; Wi-Fi was inactive.
Ten ICMP samples to the Windows peer had no loss and measured
1.285/1.673/2.014 ms minimum/average/maximum round-trip time with 0.261 ms
standard deviation. The Metal RPC worker and TLS tunnel listeners remained
healthy after the split sweep, and the measured Mac swap allocation did not
increase.

These observations establish a healthy, wired trial path. They are supporting
context, not the causal control: the Windows-local comparison is what excludes
the physical path as a necessary cause of the large RPC penalty.

## Pinned-source findings

The b12681 binaries report llama.cpp commit
[`d141011c25781519123be51019441cd710260cb2`](https://github.com/ggml-org/llama.cpp/tree/d141011c25781519123be51019441cd710260cb2).
The audit found mechanisms consistent with the result:

- One dispatcher thread drains each endpoint queue. Synchronous commands wait
  for completion, while the nominally asynchronous calls still share that
  ordered queue. Event synchronization is a queue barrier.
  [Dispatcher implementation](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/ggml-rpc.cpp#L702-L837)
- Graph submission is asynchronous, but RPC `event_wait` is a no-op because the
  backend has one stream. The RPC backend exposes no `cpy_tensor_async`.
  [RPC backend interface](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/ggml-rpc.cpp#L1323-L1392)
- When an asynchronous backend copy is unavailable, the scheduler synchronizes
  the source and destination before a blocking tensor copy. An RPC buffer can
  copy directly only when both tensors are on the same RPC server; otherwise it
  falls back to a host copy.
  [Scheduler fallback](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-backend.cpp#L2110-L2159) ·
  [RPC buffer copy](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/ggml-rpc.cpp#L1044-L1083)
- The server synchronizes all backends before tensor reads, writes, and copies.
  [Server synchronization](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/ggml-rpc.cpp#L1746-L1777)
  [Tensor handlers](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/ggml-rpc.cpp#L1860-L2100)
- The TCP transport uses blocking send/receive loops and sets `TCP_NODELAY` on
  connected and accepted sockets. A missing Nagle setting is therefore not a
  candidate explanation for this build.
  [Transport loops](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/transport.cpp#L549-L600) ·
  [Socket options](https://github.com/ggml-org/llama.cpp/blob/d141011c25781519123be51019441cd710260cb2/ggml/src/ggml-rpc/transport.cpp#L713-L789)

These source properties support synchronization, serialization, and
host-staged copying as plausible contributors. The benchmark did not measure
them independently, so the causal claim remains at the aggregate RPC boundary.

## Decision boundary

For llama.cpp b12681 on this hardware, socket-buffer, keepalive, TLS, or Ethernet
tuning is not expected to recover the observed loss. Prefer whole-model host
placement for normal operation. Reconsider cross-host layer splitting only
after an upstream RPC implementation change, a different transport/backend, or
a fresh buffer-matched benchmark demonstrates a benefit.

The separate split-performance report owns the 1/3/6-layer placement sweep.
This addendum deliberately limits itself to transport attribution.
