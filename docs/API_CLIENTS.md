# API clients

Give Consilium an OpenAPI 3.0 or 3.1 file, in JSON or YAML, and get typed code for that API and a
place to try its calls. Off until you turn on **Clients for other APIs** (Control Room → API
clients).

## Code

- **TypeScript**: one file with a type for each schema and a `Client` class. It needs `fetch` and
  nothing else.
- **Python** (3.8 or newer): one file with the same, on the standard library.

Copy it, or save it into the project folder of the open chat as `clients/<name>_client.ts` or `.py`.
A file of that name that was not generated here is left as it is. The key is never in the code: you
give it when you make the client. Both refuse redirects, so the key stays with the one server.

## Calls

A client reaches the one server you chose and no other. The panel shows the exact address, headers
and body before anything is sent. The key lies in the [Secrets vault](SECRETS_VAULT.md); you see that
it is used, and an answer that repeats it is masked.

With **Let an AI ask to call those APIs** on, the AIs see which clients and operations there are. An
AI can write an `api-call` box with an operation, its parameters and a body. Consilium checks it
against the description and puts the exact request before you on a card, and after your yes once more
in your system's own dialog. That is good for one call. If the client was changed after the question, nothing is sent. The answer goes back to the AI
as untrusted data, at most 8,000 characters of it.

## What is left out

The panel lists by name what it could not use, and why. That is: bodies that are not JSON (forms,
files), required cookies, references to other documents, and signing in with a user name and
password. For APIs that sign in through a web page, give an access token as the key. The YAML reader
refuses anchors, aliases, tags and merge keys, and names the line. Swagger 2 files have to be
converted first.

## What was tested

`tests/api-clients.test.mjs` runs both generated clients against a service on this computer and
compares what they sent. `src-tauri/src/api_clients/` and its tests cover the description, the calls
and the approval.
