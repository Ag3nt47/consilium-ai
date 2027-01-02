// A widget answer is a human message in the same conversation. Its address comes
// from the original chat event and authenticated peer state, never the widget JSON.
import { indexWidgets, WidgetReplyError, currentWidget, WIDGET_TYPES } from "./genui.mjs";
import { linkedOrigin } from "./reply-origin.mjs";
import { orderConversationEvents } from "./conversation-events.mjs";

const slug = name => name.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "");

/** Shared by card answers and Aurelia action decks. Only journal provenance can name a peer. */
export async function replyRecipient(api, conversation, author, ready) {
  if (!conversation || !author?.eventId || author.conversation !== conversation) return null;
  const { sender, eventId, via, sourceEvent } = author;
  if (!/^[a-z0-9][a-z0-9_-]{0,63}$/.test(sender) || ["human", "consilium", "all", "everyone"].includes(sender)) return null;
  if (via == null && sourceEvent == null) {
    if (!ready.includes(sender)) return null;
    const [council, off] = await Promise.all([api.getCouncil(), api.switchedOff(conversation)]);
    if (!council.members.includes(sender) || off.includes(sender)) return null;
    return { agent: sender, event: eventId, node: "", handle: "@" + sender };
  }

  // Never convert an incomplete or no longer paired origin to a local address.
  const origin = linkedOrigin(sourceEvent);
  if (!via || !origin) return null;
  const { node, event } = origin;
  const [status, switches] = await Promise.all([api.linkStatus(), api.linkedAiSwitches(conversation)]);
  const peer = status.peers.find(item => item.node_id === node);
  if (!status.enabled || !peer?.connected || node === status.node_id) return null;
  if (switches.some(s => s.node === node && s.agent === sender && (!s.on || !s.applied || s.needs_new_request))) return null;
  const computer = slug(peer.name);
  if (!computer || computer === slug(status.name) || status.peers.some(p => p !== peer && slug(p.name) === computer)) return null;
  const handle = "@" + sender + "-" + computer;
  if (!peer.handshake?.some(h => h.side === "there" && h.ai === sender && h.handle === handle)) return null;
  return { agent: sender, event, node, handle };
}

/** Check the author's availability in the card's own conversation, including replies from the dock and HUD. */
export async function widgetReply(api, conversation, widget, action, author, ready) {
  if (!author || !conversation || author.conversation !== conversation) throw new WidgetReplyError("missing-author");
  const address = await replyRecipient(api, conversation, author, ready);
  if (!address) throw new WidgetReplyError("missing-author");

  // A replacement or another answer can arrive while the address is being checked.
  const index = indexWidgets(orderConversationEvents(await api.load(conversation)));
  const now = index.latest.get(widget.id);
  if (!now || !currentWidget(index, widget) || now.sender !== author.sender || now.sourceEvent !== author.sourceEvent
    || now.via !== author.via || now.conversation !== conversation) throw new WidgetReplyError("superseded");
  const earlier = index.sent.get(`${widget.id}@${widget.version}`) ?? [];
  const once = name => WIDGET_TYPES[widget.type].actions[name]?.once;
  if (earlier.some(taken => taken.key === action.key || (once(action.action) && once(taken.action)))) {
    throw new WidgetReplyError("answered");
  }
  return { action: { ...action, recipient: address }, to: address.node ? [] : [address.agent] };
}
