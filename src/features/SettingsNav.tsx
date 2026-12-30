// The way around Settings: a rail with every pane, a search over everything in them, and one pane
// shown at a time. The panes themselves stay where they are, in App.tsx and in the features; this
// reads their headings and text from the page, so a new pane or setting is found by itself.
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { chooseSettingsPane, readSettingsPane, subscribeSettingsPane } from "./settings-pane";
import { findSettings, type SettingPlace } from "./settings-search.mjs";
import "./settings-nav.css";

interface Pane { id: string; title: string; element: HTMLElement }
interface Found extends SettingPlace { element: HTMLElement }

const paneList = (grid: Element): Pane[] => [...grid.querySelectorAll<HTMLElement>(":scope > .settings-pane")].flatMap((element) => {
  const id = element.getAttribute("aria-labelledby") ?? "";
  const heading = id ? element.querySelector(`#${CSS.escape(id)}`) : null;
  return heading ? [{ id, title: heading.textContent?.trim() ?? id, element }] : [];
});

const text = (element: Element) => (element.textContent ?? "").replace(/\s+/g, " ").trim();
/** Everything in the panes a person could be looking for: each control and heading, with the words that explain it. */
function places(panes: Pane[]): Found[] {
  return panes.flatMap((pane) => [
    { pane: pane.id, paneTitle: pane.title, label: pane.title, more: "", element: pane.element },
    ...[...pane.element.querySelectorAll<HTMLElement>(".section-label, h4, label, summary, button, legend")].flatMap((element) => {
      const label = text(element) || element.getAttribute("aria-label") || "";
      if (!label || element.closest('[aria-hidden="true"]')) return [];
      const next = element.closest(".kit-switch")?.querySelector(".kit-note") ?? element.nextElementSibling;
      return [{ pane: pane.id, paneTitle: pane.title, label, more: next?.matches("p, small, span") ? text(next) : "", element }];
    }),
  ]);
}

export function SettingsNav({ onClose }: { onClose: () => void }) {
  const rail = useRef<HTMLElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const wanted = useSyncExternalStore(subscribeSettingsPane, readSettingsPane);
  const [panes, setPanes] = useState<Pane[]>([]);
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const [found, setFound] = useState<Found[]>([]);
  const shown = panes.some((pane) => pane.id === wanted) ? wanted : panes[0]?.id ?? null;
  const dialog = () => rail.current?.closest<HTMLElement>('[role="dialog"]') ?? null;

  // The panes there are now, and again when a feature adds one of its own.
  useLayoutEffect(() => {
    const grid = dialog()?.querySelector(".settings-grid");
    if (!grid) return;
    const look = () => setPanes((now) => {
      const next = paneList(grid);
      return now.length === next.length && next.every((pane, index) => pane.element === now[index].element && pane.title === now[index].title) ? now : next;
    });
    look();
    const watch = new MutationObserver(look);
    watch.observe(grid, { childList: true });
    return () => watch.disconnect();
  }, []);
  useLayoutEffect(() => { for (const pane of panes) pane.element.hidden = pane.id !== shown; }, [panes, shown]);
  useLayoutEffect(() => () => { for (const pane of panes) pane.element.hidden = false; }, [panes]);

  // Focus goes to the search box, and back to whatever opened Settings.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    search.current?.focus({ preventScroll: true });
    return () => { if (before?.isConnected) before.focus({ preventScroll: true }); };
  }, []);
  // Escape clears the search, then closes. It is heard on the page, after everything in a pane had
  // its turn, so an editor or a small window inside Settings keeps its own Escape.
  const escape = useRef(() => {});
  useEffect(() => { escape.current = () => (query ? (setQuery(""), search.current?.focus()) : onClose()); });
  useEffect(() => {
    const hear = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      const mine = dialog(), target = event.target as Element | null;
      const open = [...document.querySelectorAll('[aria-modal="true"], .palette-backdrop, dialog[open]')];
      // The Control Room stands behind Settings when Settings was opened from it.
      if (!mine || open.some((other) => other !== mine && !other.matches(".control-room") && (mine.contains(other) || mine.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING))) return;
      if (target !== document.body && !mine.contains(target)) return;
      escape.current();
    };
    document.addEventListener("keydown", hear);
    return () => document.removeEventListener("keydown", hear);
  }, []);

  useEffect(() => { setFound(query.trim() ? findSettings(query, places(panes)) : []); setAt(0); }, [query, panes]);

  const go = (place: Found) => {
    chooseSettingsPane(place.pane);
    setQuery("");
    // After the pane is on the screen: open what folds it away, bring it into view and mark it.
    window.requestAnimationFrame(() => {
      const target = place.element;
      if (target.matches(".settings-pane")) { target.focus({ preventScroll: true }); return; }
      // A folded part's own heading is seen while it is folded; anything else in it is not.
      let fold = (target.tagName === "SUMMARY" ? target.parentElement?.parentElement : target)?.closest("details");
      for (; fold; fold = fold.parentElement?.closest("details")) fold.open = true;
      target.scrollIntoView({ block: "center" });
      (target.querySelector<HTMLElement>("input, select, textarea") ?? (target.matches("button, summary") ? target : target.closest<HTMLElement>(".settings-pane")))?.focus({ preventScroll: true });
      target.setAttribute("data-found", "");
      window.setTimeout(() => target.removeAttribute("data-found"), 2400);
    });
  };
  const keys = (event: KeyboardEvent) => {
    if (event.key === "Enter" && found[at]) { event.preventDefault(); go(found[at]); return; }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    if (query.trim()) { setAt((now) => Math.max(0, Math.min(found.length - 1, now + step))); return; }
    const to = panes[Math.max(0, Math.min(panes.length - 1, panes.findIndex((pane) => pane.id === shown) + step))];
    if (!to) return;
    chooseSettingsPane(to.id);
    // From a name in the rail the focus goes along; from the search box it stays, to go on typing.
    if (event.target !== search.current) rail.current?.querySelectorAll<HTMLElement>(".settings-sections button")[panes.indexOf(to)]?.focus();
  };
  useEffect(() => { rail.current?.querySelector('[data-at="true"]')?.scrollIntoView({ block: "nearest" }); }, [at, found]);

  return (
    <nav ref={rail} className="settings-rail" aria-label="Settings sections" onKeyDown={keys}>
      <input ref={search} type="search" value={query} placeholder="Find a setting" aria-label="Find a setting" spellCheck={false}
        aria-controls="settings-found" onChange={(event) => setQuery(event.target.value)} />
      {query.trim() ? (
        <div id="settings-found" className="settings-found">
          <p className="settings-found-count" role="status">{found.length ? `${found.length} found` : "Nothing by that name. Try another word for it."}</p>
          {found.map((place, index) => (
            <button key={index} type="button" data-at={index === at} tabIndex={-1} onMouseMove={() => setAt(index)} onClick={() => go(place)}>
              <span>{place.label}</span><small>{place.paneTitle}</small>
            </button>
          ))}
        </div>
      ) : (
        <div className="settings-sections">
          {panes.map((pane) => (
            <button key={pane.id} type="button" aria-current={pane.id === shown ? "true" : undefined} onClick={() => chooseSettingsPane(pane.id)}>{pane.title}</button>
          ))}
        </div>
      )}
    </nav>
  );
}
