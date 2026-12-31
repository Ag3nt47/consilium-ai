# Gateway for other apps

Lets a custom GPT, a connector on claude.ai or a script use a few fixed actions in Consilium. Off
until you turn on **Let other apps reach Consilium** (Control Room → Gateway for other apps).

## What an app can do

You choose from this list for each app, and in which conversations. There is nothing else: no action
runs a command, changes a file, answers a request or speaks as you.

| Action | What it does |
|---|---|
| `status` | Whether the AIs work, and how much waits for you |
| `list_conversations` | Titles of the conversations you allowed |
| `read_conversation` | Their newest messages, secrets masked, command output left out |
| `list_waiting` | Questions that wait for your answer. They are answered in Consilium only. |
| `task_board` | The task board, which all conversations share |
| `post_note` | A note marked as outside text and written as a quotation. It starts no work. |
| `suggest` | A message for you to look at. It goes into your message box if you choose, and you send it. |

Three ways to call the same actions: `POST /v1/<action>` with JSON, a tool server at `POST /mcp`
(Model Context Protocol, streamable HTTP with JSON answers), and `GET /openapi.json` for the
description of what that app may do.

## How it is guarded

- It listens on 127.0.0.1 only, and only while the switch is on and at least one app is let in.
- Your system's own dialog shows what an app will be able to do before it gets a key. The key is
  shown once. Consilium keeps only its SHA-256 digest. Putting an app out ends its key at once.
- Requests for another host name, or from a web page, are refused. A request is at most 64 KB and
  15 seconds long. An app may ask 60 times a minute, and after 20 wrong keys in a minute only right
  keys are looked at.
- A conversation an app was not given reads like one that does not exist.
- The panel lists what each app did, without what was said.

## From the internet

Apps on the web need a tunnel. Consilium brings none and installs none. If `cloudflared` or
`tailscale` is on this computer, the panel shows the exact command, and starts it only after you
press **Open** and approve it in your system's own dialog. The tunnel closes when you close it,
switch the gateway off, put the last app out or quit Consilium, and after four hours at the latest.
If Consilium crashes or is killed, it cannot end the tunnel program: end that yourself. Nothing
answers behind it until Consilium runs again, and then its old address is refused.
You can also give the https address of a tunnel you run yourself.

- **Custom GPT**: paste the description that came with the key into its Actions, and choose API key,
  Bearer.
- **claude.ai**: add a custom connector with the address `https://<tunnel>/mcp`. A sign-in page of
  the gateway asks for the key (OAuth 2.1 with PKCE). It sends its answer only to claude.ai,
  claude.com, chatgpt.com, chat.openai.com or a program on the computer you are using.

A quick Cloudflare tunnel has a new address each time it opens.

## What was tested

`src-tauri/src/gateway/` and `gateway_tests.rs` use real connections on this computer, and a
stand-in for the tunnel program. It was not tried with a real tunnel, with ChatGPT or with
claude.ai.
