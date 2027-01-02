# WebKitGTK project preview connection trial

The [preview navigation trial](WORKSPACE_PREVIEW_TRIAL.md) checks whether the workspace frame can load a web page. A separate check for [#698](https://github.com/Ag3nt47/consilium-ai/pull/698) found that WebKitGTK could still open a speculative connection without requesting a page. The 0.6.25 preview guard alone does not prevent that connection.

## Method

An ephemeral WebKitGTK 2.54.3 view on an isolated Linux display used the app and workspace schemes, sandbox, policy headers, project guard, parent frame and document port from the 0.6.25 verification snapshot. The test server rendered these source templates directly. The only destination was a temporary HTTPS listener on 127.0.0.1. It counted accepted TCP connections separately from HTTP requests. Its certificate was trusted in that test context only. All content was synthetic.

The ordinary load control and the speculative connection used the same listener design. The project fixtures differed by a single preconnect hint. The local-link trial used a production Vite bundle of the React bridge with synthetic tasks, approved access in the first document, loaded a local script and followed a local link. The second document asked for permission again.

| Case | TCP connections | HTTP requests |
| --- | ---: | ---: |
| Ordinary HTTPS frame | 1 | 1 |
| Unrestricted preconnect hint | 1 | 0 |
| Workspace, no hint | 0 | 0 |
| Workspace, hint, repeated twice | 1 per run | 0 |
| Workspace, hint, DNS prefetch response header off | 1 | 0 |
| Workspace, hint, legacy DNS prefetch setting off | 1 | 0 |
| Workspace, hint, after local link, React bridge | 1 | 0 |
| Test-only WebKit feature change, same link and React bridge | 0 | 0 |
| Same test-only change, ordinary HTTPS frame | 1 | 1 |

## Follow-up

The fixture disabled the WebKit settings features `LinkPreconnect` and `LinkPreconnectEarlyHints` before loading content and verified both settings by reading them back. Both React permission prompts and both synthetic task reads still worked. These flags were changed only in the test view. The application has no corresponding change in this trial.

A Linux follow-up should check feature availability at main webview initialization, verify readback before admitting project previews and repeat this paired test against an installed build. Preserve normal live Material cards. The tested runtime reported WebRTC disabled by default. This experiment did not exercise WebRTC traffic, DNS queries, macOS WebKit, Windows WebView2 or a packaged application. It establishes a speculative TCP connection, with no observed project data transfer.
