# Project HTML preview navigation trial

This trial checks the navigation issue in [#686](https://github.com/Ag3nt47/consilium-ai/pull/686) against the preview design from `ff92cd6`. The main window allows HTTPS frames for live Material cards. The project document's own resource policy and click guard still allowed a scripted change of its own address.

## Linux WebKitGTK results

An ephemeral WebKitGTK 4.1 view on an isolated display registered the `tauri` and `consilium-workspace` schemes. The synthetic parent used the app CSP from `tauri.conf.json` and a sandbox allowing scripts only. The project response included the HTML policy from `project_workspace.rs` as a header and meta element, the no-referrer policy and the same preview guard with a test token. A temporary certificate was trusted for the loopback host in that context only. The sole HTTPS destination was a local server bound to `127.0.0.1`. No account, project data or external website was involved.

| Trial | Loopback HTTPS requests | Observations |
| --- | ---: | --- |
| Direct project frame | 1 | The server received a GET for the fixed test path. |
| Same project inside the workspace-only parent | 0 | The rendered page asked for a synthetic bridge response and acknowledged it. |
| Local script followed by a local link | 0 | The script loaded, the link opened a second document and both sent requests over distinct ports. The second document acknowledged its reply. |

The test server assembled the responses from the source policies and scripts and substituted the test route in `workspace_frame.html`. Only the initial outer request used the frame marker. The inner route retained its revision and draft nonce. The parent reported the expected outer address on both ports. The test host answered with a fixed success flag.

## Regression checks and scope

Run `node --test --test-concurrency=1 tests/window-bridge.test.mjs tests/project-workspace.test.mjs tests/update-match.test.mjs` and `node scripts/update-match.mjs`. The 47 tests passed. Update Match retained the separate optional module renderer gap tracked in #574.

The native Rust regression is `only_explicit_webkit_preview_requests_get_a_workspace_only_parent`. The local trial used WebKitGTK directly. Rust compilation, packaged desktop checks, macOS WebKit and Windows WebView2 remain for native CI and installed testing. Repeat the loopback trial on those builds, including a second Allow prompt after a local link. Windows keeps its scoped WebView2 guard. This trial covers frame navigation only. It leaves the WebRTC and speculative networking work in #698 separate.
