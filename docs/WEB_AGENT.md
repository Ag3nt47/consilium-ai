# The AIs in a browser, and web tests

With **Settings, Tools, "A browser for the AIs, one approved plan at a time"** (`web_agent`, off until you turn it on) an
AI can write a plan for a browser. Nothing happens until you approve it, and each plan is asked
about once.

## What a plan is

```browse
{"goal":"Join works","steps":[
  {"open":"http://localhost:5173/join"},
  {"fill":"Name","text":"Ada"},
  {"click":"Join"},
  {"expect":"Welcome, Ada"},
  {"shot":"welcome"}
]}
```

The steps are: open, click, fill, choose, press, wait, expect, expect_gone, expect_address,
expect_response, size and shot. At most 25 of them. Things on the page are named by the words a
person sees. No step runs a script, opens a file, downloads or signs in.

The approval card says every step and every place in full. What it does not say is not done.

## The browser

Consilium starts a Chrome, Edge, Brave or Chromium that is already on the computer. If there is
none, the panel says so and installs nothing. The browser

- has no window (unless you ask to see it in the panel) and an empty profile, so none of your sign-ins are in it; the profile is deleted
  when it closes;
- reaches only the places on the card. Every request is checked before it leaves, names of other
  places do not resolve, and what was turned away is listed in the result;
- closes windows a page tries to open, refuses downloads, and answers questions of a page with No;
- does not go through a proxy, because it may reach nothing but the places on the card: where the
  system needs one for the web, pages on the web do not open;
- closes ten minutes after its last step, and with the app.

The result goes into the conversation: each step, the page's outline, its failed requests and
errors, and the pictures. Text from a page is marked as coming from the page. **What a page shows is
sent to the AIs in the chat**, so approve a plan for a private page only if they may read it.

## After an unexpected shutdown

Each browser gets its own temporary profile and a unique launch ID. While the session is live,
Consilium holds a lock on its profile. On restart, Consilium skips locked profiles and asks each
remaining browser to confirm its launch ID and exact profile path over its local control connection.
Only a match on that connection lets Consilium ask the browser to close.

Cleanup checks that the original directory and ownership record are still in place. It checks
nested folders for mount points and leaves a closed record for a retry if a file is still busy.
Older unmarked profiles and sessions that cannot confirm their identity are left alone.

## Web tests

The panel **Browser and web tests** (`?webtests=1` in the browser demo) keeps plans as tests. You press Run
beside its steps; each run has a new browser. A test can also watch how the page looks: the first
picture is kept, and a later one that differs in more than 0.2 % of its points fails, with both
shown, until you accept the new one.

## Not done

It is one page at a time, without sound or video. It does not work in your own browser or your own
profile, and it does not drive other apps; that is `computer-control`.

Code: `src-tauri/src/web_agent/`, `src/features/web-agent/`. The tests in `web_agent/tests.rs` use a
real browser where one is installed, and say so where there is none.
