# Phone bridges: Telegram, Discord and Matrix

Write to your AIs from your phone through a bot of your own. Off until you turn on **Telegram,
Discord and Matrix** (Control Room → Phone bridges). Signal keeps its own setup and is the only one
of the four that is end-to-end encrypted: Telegram, Discord or your Matrix homeserver can read what
passes through a bot. Consilium says so in your system's own dialog before it connects.

## Setting one up

The bot's token goes into the [Secrets vault](SECRETS_VAULT.md), so turn that on first. The panel
lists the steps for each service. Every one ends with a code of eight characters that you send from
your phone within ten minutes. That chat is then the only one the bridge listens to.

- **Telegram**: a bot from BotFather, in a private chat. Groups are ignored.
- **Discord**: a bot that shares a server with you, in a direct message. Consilium looks for new
  messages every three seconds.
- **Matrix**: a second account, in a room with you and nobody else, with encryption off. Consilium
  cannot read encrypted rooms and refuses them. The members are checked before every message it
  sends, and it stops when somebody else is in the room.

## What you can say

| Words | What happens |
|---|---|
| `status` | Tasks, usage left, and how much waits for you |
| `requests` | The questions you can answer from there, each with its mark |
| `approve <mark>`, `deny <mark>` | Answers one of them |
| `stop` | Stops the AIs in the newest conversation |
| `help` | This list |
| anything else | Goes to your AIs in the newest conversation of this computer |

You choose what comes back: answers to what you wrote from there (the default), also requests, or
everything the AIs say. Secrets are masked and the output of shell commands is left out.

## Safeguards, the same for all three

- **Allowlist**: one person in one chat. Anyone else gets no answer, and their words are not kept.
- **Replay**: each message counts once. What was seen is on disk before it is acted on, so a
  restart or a service that sends twice changes nothing. If that list is damaged, the bridge stops.
- **Freshness**: a message older than ten minutes is not acted on, and you are told so.
- **Rate**: at most twenty messages a minute.
- Forwarded, edited and non-text messages are not taken as your words. Pictures and files are not
  read.
- A request can be answered only by the mark it was shown with. A yes to something an AI asked in
  words lets it act with the access it has on this computer. Command boxes, tool calls, installs,
  administrator rights and what an optional feature asks are answered at the computer only. A
  message that imitates such an approval is refused.
- No listener: Consilium asks the service for news. It follows no redirects and uses https, except
  for a server on this computer.

Two programs cannot read one Telegram bot at the same time, so give each computer its own bot.

## What was tested

`src-tauri/src/messenger/` and `messenger_tests.rs` run all three bridges with real turns against
servers on this computer that answer as the three services document. They were not run with
accounts on the real services.
