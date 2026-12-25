# Guides on demand

Every request to an AI starts with instructions: who is in the conversation, what it may do, what
needs approval, and how to use Consilium's features (cards, 3D models, films, status boxes, files,
windows, window control, HUD scenes, the tool catalogue). The features took more than half of it,
and most requests use none of them.

With **Explain features to cloud AIs only when needed** (Settings → Council and automation; on
unless you turn it off), a cloud AI gets:

- everything about roles, approvals, access, commands and safety, always;
- one line for each feature there is;
- the full guide for each feature the conversation calls for: your words ask for it, or it has
  been used here before. Once a conversation has a guide it keeps it.

For anything else the AI replies `GUIDE: <name>` and is asked again at once with that guide. You
do not see that exchange, and the tokens of both requests are counted together under **usage**.

Local AIs already had short instructions of their own and are not affected.

## What it saves

It shortens the instructions, not the conversation. In a short chat the instructions are most of
what is sent; in a long one the conversation is, and the saving is a smaller share of the whole.
Providers also charge less for a beginning they have seen before, so the saving in cost is smaller
than the saving in length. The measured lengths are in the changelog.

## If something seems to be missing

If an AI stops offering cards or windows where you want them, say so in the request ("show it as a
chart"), or turn the switch off.

`src-tauri/src/guides.rs` holds the words, the list and the asking.
