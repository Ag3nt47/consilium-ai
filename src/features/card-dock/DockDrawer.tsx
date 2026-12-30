import { useEffect, useState } from "react";
import { api, onEvent } from "../../api";
import { orderConversationEvents } from "../../conversation-events.mjs";
import { WIDGET_TYPES, indexWidgets, parseWidget, type WidgetIndex } from "../../genui.mjs";
import { AwayCard } from "../../WidgetCard";
import { Drawer, EmptyState } from "../kit";
import type { PanelProps } from "../registry";
import { setDock, toggleDocked, useDock } from "./store";
import { folded, keyOf, moved } from "./dock.mjs";

type Read = Record<string, WidgetIndex | "gone">;

/** What each conversation says about its cards, read again when one of its messages arrives. */
function useIndexes(wanted: readonly string[]): Read {
  const [read, setRead] = useState<Read>({});
  const names = [...new Set(wanted)].sort().join("\n");
  useEffect(() => {
    let over = false;
    const all = names ? names.split("\n") : [];
    const newest = new Map<string, number>(), timers = new Map<string, number>();
    const load = async (id: string) => {
      const mine = (newest.get(id) ?? 0) + 1;
      newest.set(id, mine);
      let index: WidgetIndex | "gone";
      try { index = indexWidgets(orderConversationEvents(await api.load(id))); } catch { index = "gone"; }
      if (!over && newest.get(id) === mine) setRead((now) => ({ ...now, [id]: index }));
    };
    all.forEach((id) => void load(id));
    // A burst of messages is one reading.
    const heard = onEvent((event) => {
      if (!event.conversation || !all.includes(event.conversation)) return;
      const id = event.conversation;
      window.clearTimeout(timers.get(id));
      timers.set(id, window.setTimeout(() => void load(id), 250));
    });
    return () => { over = true; timers.forEach((timer) => window.clearTimeout(timer)); void heard.then((stop) => stop()); };
  }, [names]);
  return read;
}

const titleOf = (index: WidgetIndex, id: string) => {
  const newest = index.latest.get(id), source = newest && index.sources.get(`${id}@${newest.version}`);
  const parsed = source ? parseWidget(source) : null;
  return parsed?.ok ? { title: parsed.widget.title, label: WIDGET_TYPES[parsed.widget.type].label } : null;
};

export function DockDrawer({ ctx, onClose }: PanelProps) {
  const dock = useDock();
  const read = useIndexes([...dock.map((card) => card.conversation), ...(ctx.conversation ? [ctx.conversation] : [])]);
  const [names, setNames] = useState<Record<string, string>>({});
  useEffect(() => { api.list().then((all) => setNames(Object.fromEntries(all.map((one) => [one.id, one.title]))), () => {}); }, [ctx.conversation]);
  const here = ctx.conversation ? read[ctx.conversation] : undefined;
  const offered = here && here !== "gone" ? [...here.latest.keys()].reverse()
    .filter((id) => !dock.some((card) => card.conversation === ctx.conversation && card.id === id))
    .map((id) => ({ id, card: titleOf(here, id) })).filter((one) => one.card) : [];
  const add = (id: string) => { const why = toggleDocked({ conversation: ctx.conversation!, id }); if (why) ctx.toast(why); };
  return (
    <Drawer title="Dock" note="Cards you kept, each in its newest version." className="card-dock" onClose={onClose}>
      {!dock.length && <EmptyState title="Nothing docked.">Press Dock on a card in the chat, or choose one below. It stays here when you open another conversation.</EmptyState>}
      {dock.map((card, at) => {
        const key = keyOf(card), index = read[card.conversation];
        const known = index && index !== "gone" ? titleOf(index, card.id) : null;
        const name = known?.title ?? card.id;
        return (
          <section key={key} aria-label={name}>
            <header>
              <button type="button" className="dock-fold" aria-expanded={!card.folded} onClick={() => setDock(folded(dock, key))}><span aria-hidden="true">{card.folded ? "▸" : "▾"}</span> {name}</button>
              <button type="button" className="btn ghost small-btn" aria-label={`Move ${name} up`} disabled={!at} onClick={() => setDock(moved(dock, key, -1))}>↑</button>
              <button type="button" className="btn ghost small-btn" aria-label={`Move ${name} down`} disabled={at === dock.length - 1} onClick={() => setDock(moved(dock, key, 1))}>↓</button>
              <button type="button" className="btn ghost small-btn" aria-label={`Take ${name} out of the dock`} onClick={() => toggleDocked(card)}>×</button>
            </header>
            <small className="kit-note">{card.conversation === ctx.conversation ? "In this conversation" : `In ${names[card.conversation] ?? "another conversation"}`}</small>
            {!card.folded && (!index ? <p className="kit-note" role="status">Reading the card…</p>
              : index === "gone" || !known ? <p className="kit-note">{index === "gone" ? "Its conversation can no longer be read." : "The card is not in its conversation any more."} Take it out with ×.</p>
              : <AwayCard conversation={card.conversation} id={card.id} index={index} />)}
          </section>
        );
      })}
      {offered.length > 0 && <div className="dock-offer"><h4>More in this conversation</h4>{offered.slice(0, 20).map(({ id, card }) => (
        <button key={id} type="button" className="btn ghost" onClick={() => add(id)}><span>{card!.title}</span><small>{card!.label}</small></button>
      ))}</div>}
    </Drawer>
  );
}
