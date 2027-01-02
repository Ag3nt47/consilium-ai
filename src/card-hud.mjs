// Which of the person's cards are on the Aurelia HUD, and what becomes of them there.
//
// A card goes to the HUD only when the person asks ("Show on HUD" on the card). From then on,
// for as long as its window is open there and this run of the app lasts:
//
//   - a newer version of the card that arrives in its conversation is sent to the same
//     storyline and window, so Aurelia changes the card where it stands;
//   - what the person answers in it comes back and is handed to the card's own router, the one
//     a click on the card in the chat goes through, so the same rules decide whether it is sent
//     and the AI that drew the card gets the same line;
//   - closing the window on the HUD ends all of that for the card. Nothing else does: a card's
//     scene asks Aurelia to keep it until it is closed (`ttl_seconds: null`), because the
//     person put it there to look at.
//
// Nothing is kept for later. If Aurelia is not there when the person asks, nothing is sent and
// nothing waits. When the link to Aurelia drops, every card is forgotten, because its windows
// went with it.
//
// Everything it needs is handed in, so it runs the same in the app and in a test:
//
//   send(message)                               -> true when the message went out on the link
//   dispatch(conversation, card, action, payload)
//                                               -> { ok: true } or { ok: false, reason }, as the
//                                                  card's router answers, the reason in words
//   captionsOnly(conversation)                  -> whether Consilium is reading replies aloud there
//   onChange()                                  -> something a card in the chat shows has changed

import { cardAnswer, cardStoryline, cardWindow, sceneFromCard } from "./card-scene.mjs";
import { snapshotScene } from "./diagram-hud.mjs";
import { currentWidget, parseWidget } from "./genui.mjs";
import { isSceneFocus, readUserAction, toWire, wireStoryline } from "./scene.mjs";

/** An answer names the version it was given in, so the last few versions sent are kept to read it against. */
const KEPT_VERSIONS = 8;
/** Only the cards of this sitting are remembered, and only so many of the ones that have gone. */
const KEPT_NOTES = 200;
/** The refusals that are about the card itself. A pointer sent too fast is not. */
const REFUSALS = ["invalid_message", "too_many_storylines", "not_owner"];
const REPLACED = "Aurelia has an earlier card with the same version. Close its window on the HUD before showing this card.";
const UNSENT = "An answer given on the HUD was not sent";

// Scene v1 names these targets by ID, never by a field value or the text of a change.
// Only keys in the checked version actually shown can cross the link.
function hasTarget(entry, key) {
  if (entry.snapshot) return false;
  const card = entry.cards.get(entry.version);
  switch (card.type) {
    case "poll": return card.data.options.some((item) => item.id === key);
    case "form": return card.data.fields.some((item) => item.id === key);
    case "diff": return card.data.changes.some((item) => item.id === key);
    case "approval": return ["approve_once", "approve_session", "reject"].includes(key);
    default: return false;
  }
}

export function createCardHud({ send, dispatch, captionsOnly = () => false, onChange = () => {} }) {
  /** Storyline on the bus -> the card shown under it. */
  const shown = new Map();
  /** Storyline on the bus -> why a card that was there no longer is, for the card in the chat to say. */
  const gone = new Map();
  const wireOf = (conversation, cardId) => wireStoryline(conversation, cardStoryline(cardId));

  // Aurelia has one pointer. A quick move to another card can replace a pending leave.
  const listeners = new Set();
  let incoming = null;
  let outgoing = null;
  function highlight(next) {
    if (incoming?.entry === next?.entry && incoming?.key === next?.key) return;
    incoming = next;
    for (const listener of listeners) listener();
  }
  function forgetFocus(entry) {
    if (!entry || outgoing?.entry === entry) outgoing = null;
    if (!entry || incoming?.entry === entry) highlight(null);
  }

  /** Sends one version of a card. Nothing is remembered here. */
  function hand(conversation, card) {
    const has = cardWindow(card);
    if (!has.ok) return has;
    const made = sceneFromCard(card, { storylineId: cardStoryline(card.id) });
    if (!made.ok) return { ok: false, reason: made.error };
    // While Consilium reads replies aloud itself, Aurelia is asked to caption and not speak.
    if (!send(toWire(made.scene, conversation, { captionsOnly: captionsOnly(conversation) }))) return { ok: false, reason: "Aurelia is not running." };
    return { ok: true };
  }

  function drop(wire, why) {
    forgetFocus(shown.get(wire));
    shown.delete(wire);
    gone.set(wire, why);
    if (gone.size > KEPT_NOTES) gone.delete(gone.keys().next().value);
  }

  /** The person answered in the card's window. */
  function answer(entry, frame) {
    const read = readUserAction(frame);
    const card = read && read.version !== null ? entry.cards.get(read.version) : undefined;
    const got = card
      ? cardAnswer(frame, { conversation: entry.conversation, storylineId: entry.storyline, card })
      : { ok: false, reason: read ? "It does not name a version of the card that was on the HUD." : "It is not one Aurelia's contract allows." };
    if (!got.ok) {
      entry.note = `${UNSENT}: ${got.reason}`;
      return;
    }
    // From here it is a click on the card: the router decides, by the rules the chat has.
    Promise.resolve().then(() => dispatch(entry.conversation, card, got.action, got.payload)).then(
      (result) => { entry.note = result.ok ? "" : `${UNSENT}: ${result.reason}`; },
      () => { entry.note = `${UNSENT}. Answer the card here.`; },
    ).then(onChange);
  }

  return {
    /**
     * Puts a card on the HUD because the person asked. `{ ok: true }`, or `{ ok: false, reason }`
     * when the card has no window to show, Aurelia's contract refuses its shape, or Aurelia is
     * not there. A refusal sends nothing and leaves nothing waiting.
     */
    show(conversation, card) {
      const wire = wireOf(conversation, card.id);
      if (shown.get(wire)?.replaced) return { ok: false, reason: REPLACED };
      const sent = hand(conversation, card);
      if (sent.ok) {
        const entry = { conversation, storyline: cardStoryline(card.id), id: card.id, version: card.version, cards: new Map([[card.version, card]]), behind: 0, note: "" };
        if (shown.has(wire)) forgetFocus(shown.get(wire));
        shown.set(wire, entry);
        gone.delete(wire);
      } else if (!shown.has(wire)) {
        drop(wire, sent.reason);
      }
      onChange();
      return sent.ok ? { ok: true } : sent;
    },

    /** A still picture is a deliberate, one-time send. Keep neither pixels nor a card to answer. */
    showSnapshot(conversation, card, png) {
      const made = snapshotScene(card, png);
      if (!made.ok) return made;
      const wire = wireOf(conversation, card.id);
      const previous = shown.get(wire);
      if (previous?.replaced) return { ok: false, reason: REPLACED };
      if (previous && previous.version > card.version) return { ok: false, reason: "A newer version is already on the HUD." };
      if (!send(toWire(made.scene, conversation))) return { ok: false, reason: "Aurelia is not running." };
      if (previous) forgetFocus(previous);
      shown.set(wire, { snapshot: true, conversation, id: card.id, version: card.version, cards: new Map(), note: "" });
      gone.delete(wire);
      onChange();
      return { ok: true };
    },

    /**
     * Called with the conversation's newest record of its cards (`indexWidgets`): a card on the
     * HUD that has a newer version there, written out or made by an edit, is sent again under
     * the same storyline and window. A version that cannot go (it is loading, it failed, its
     * kind changed to one that is not carried) is not sent: the window keeps what it shows.
     */
    sync(conversation, index) {
      let changed = false;
      for (const [wire, entry] of shown) {
        if (entry.snapshot || entry.conversation !== conversation) continue;
        const newest = index.latest.get(entry.id)?.version ?? 0;
        // Focus frames carry no message ID. If another card reused this version, even
        // matching keys may now mean different choices. Keep the old window separate.
        if (newest === entry.version) {
          const displayed = entry.cards.get(newest);
          const replaced = !!displayed.origin?.eventId && !currentWidget(index, displayed);
          if (replaced !== !!entry.replaced) {
            forgetFocus(entry);
            entry.replaced = replaced;
            changed = true;
          }
          continue;
        }
        if (newest < entry.version || newest === entry.behind) continue;
        const source = index.sources.get(`${entry.id}@${newest}`);
        const parsed = source === undefined ? { ok: false, error: "its source is not in the newest messages." } : parseWidget(source);
        // An action is for the exact message shown, even when a later card reuses its ID and version.
        if (parsed.ok) parsed.widget.origin = { eventId: index.latest.get(entry.id).eventId, source };
        forgetFocus(entry);
        const sent = parsed.ok ? hand(conversation, parsed.widget) : { ok: false, reason: parsed.error };
        if (sent.ok) {
          entry.cards.set(newest, parsed.widget);
          if (entry.cards.size > KEPT_VERSIONS) entry.cards.delete(entry.cards.keys().next().value);
          Object.assign(entry, { version: newest, behind: 0, replaced: false, note: "" });
        } else {
          // Tried once. The next version is tried when it comes.
          Object.assign(entry, { behind: newest, note: `The HUD still shows version ${entry.version}. Version ${newest} was not sent: ${sent.reason}` });
        }
        changed = true;
      }
      if (changed) onChange();
    },

    /** Display-only. Never feed a pointer back through the answer router. */
    subscribeFocus(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    focused(conversation, id, version) {
      const entry = incoming?.entry;
      return entry && entry.conversation === conversation && entry.id === id && entry.version === version
        ? incoming.key : null;
    },
    clearFocus() { forgetFocus(); },
    point(conversation, id, version, key, active) {
      const wire = wireOf(conversation, id);
      const entry = shown.get(wire);
      if (!entry || entry.conversation !== conversation || entry.id !== id || entry.version !== version
        || entry.behind || entry.replaced || typeof active !== "boolean" || !hasTarget(entry, key)) return false;
      const current = outgoing?.entry === entry && outgoing.key === key;
      if (active === current) return false;
      if (!send({ type: "SYNC_FOCUS", storyline_id: wire, source_window: id, focus_key: key, active })) return false;
      outgoing = active ? { entry, key } : null;
      return true;
    },

    /**
     * Something Aurelia sent. True when it is about one of these cards, and so nobody else's
     * business; false when it is not.
     */
    receive(frame) {
      const wire = typeof frame?.storyline_id === "string" ? frame.storyline_id : "";
      const entry = shown.get(wire);
      // A card that has gone still owns its storyline's last messages (the resolve after a close).
      if (!entry) return gone.has(wire);
      if (frame.type === "SYNC_FOCUS") {
        if (!entry.behind && !entry.replaced && isSceneFocus(frame) && frame.source_window === entry.id && hasTarget(entry, frame.focus_key)) {
          if (frame.active !== false) highlight({ entry, key: frame.focus_key });
          else if (incoming?.entry === entry && incoming.key === frame.focus_key) highlight(null);
        }
        return true;
      }
      if (frame.type === "WINDOW_CLOSED") {
        if (frame.window_id === entry.id) drop(wire, "Closed on the HUD.");
      } else if (frame.type === "SCENE_RESOLVE") {
        drop(wire, frame.resolved_by === "ttl" ? "Folded away on the HUD after going unanswered." : "Closed on the HUD.");
      } else if (frame.type === "ERROR") {
        if (!REFUSALS.includes(frame.code)) return true;
        const why = typeof frame.message === "string" && frame.message ? frame.message : "Aurelia refused the card.";
        if (entry.cards.size < 2) {
          drop(wire, `Aurelia did not show this: ${why}`);
        } else {
          // A newer version was refused. The window keeps the one before it.
          forgetFocus(entry);
          entry.cards.delete(entry.version);
          const kept = Math.max(...entry.cards.keys());
          Object.assign(entry, { behind: entry.version, version: kept, note: `The HUD still shows version ${kept}. Aurelia refused the newer one: ${why}` });
        }
      } else if (frame.type === "USER_ACTION" && !entry.snapshot && !entry.replaced) {
        answer(entry, frame);
      }
      onChange();
      return true;
    },

    /** What the card in the chat says: whether it is on the HUD, which version, and anything to tell. */
    status(conversation, cardId) {
      const wire = wireOf(conversation, cardId);
      const entry = shown.get(wire);
      if (entry?.replaced) return { on: true, version: entry.version, replaced: true, note: REPLACED };
      if (entry?.snapshot) return { on: true, version: entry.version, snapshot: true, note: "" };
      return entry ? { on: true, version: entry.version, note: entry.note } : { on: false, version: 0, note: gone.get(wire) ?? "" };
    },

    /** The link to Aurelia dropped: its windows went with it. */
    reset() {
      if (!shown.size && !gone.size) return;
      forgetFocus();
      shown.clear();
      gone.clear();
      onChange();
    },
  };
}
