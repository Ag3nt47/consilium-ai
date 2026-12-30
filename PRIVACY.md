# Privacy

**Consilium collects nothing.** There are no accounts, analytics, telemetry, crash reporters or ads.

## What stays on your computer

- Your conversations, stored as files in the app's data folder. Delete a conversation in the app to remove it.
- With **Search by meaning** switched on (it is off unless you turn it on), an index of your messages as numbers, made by a model on this computer. See [docs/SEARCH_BY_MEANING.md](docs/SEARCH_BY_MEANING.md).
- Your preferences (theme, effects, update checks), stored in the app's local storage.

## What leaves your computer, and to whom

| When | What is sent | To |
| --- | --- | --- |
| You send a message to ChatGPT | The conversation so far | OpenAI, through the Codex CLI and your ChatGPT account. OpenAI's privacy policy applies. |
| You send a message to Claude | The conversation so far | Anthropic, through Claude Code and your Claude account. Anthropic's privacy policy applies. |
| You send a message to Gemini (if you added it) | The conversation so far | Google, through the Antigravity CLI (or the Gemini CLI) and your Google account. Google's privacy policy applies. |
| You press **self-check** | A one-line test message | Each AI in the council |
| Any message to an AI | Council memory and the project's CONSILIUM.md, if any | That AI's company |
| An AI with Read, Edit or Full access works in a project folder | Whatever files that AI's tool reads there | That AI's company, as part of its turn |
| Once a day, if "Check for updates" is on | A request for the latest release (no identifying data beyond what any web request carries) | GitHub's public API |
| While the direct link is enabled | A local discovery announcement with a temporary service name, local IPv4 address and PeerLink port | Devices on the same private network |
| You send a LAN note | The note, over the authenticated PeerLink connection | The linked computer you select |

Only the AIs you address receive a message. Turning off update checks in Settings stops the GitHub request.

## Credentials

Consilium never sees your OpenAI, Anthropic or GitHub passwords, keys or tokens. Sign-ins happen in each provider's own tool and browser page.

Three features are off until you turn them on, and use the network when they are. [Phone bridges](docs/PHONE_BRIDGES.md) send answers and the wording of requests through Telegram, Discord or your Matrix server, which can read them. The [gateway](docs/LOCAL_GATEWAY.md) gives an app you let in what you chose for it, and is reachable from the internet only while a tunnel you opened runs. [API clients](docs/API_CLIENTS.md) send the calls you approve to the server you chose. Tokens and keys for these lie encrypted in the [Secrets vault](docs/SECRETS_VAULT.md) on this computer.
