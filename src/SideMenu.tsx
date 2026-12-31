import { useCallback, useEffect, useState } from "react";

/** `shown` beside the chat; `hidden` until the Menu button is pressed; `hover` slides out from the left edge. */
export type MenuMode = "shown" | "hidden" | "hover";

/** How long the mouse may stray onto the chat before the menu slides back. */
const LEAVE_MS = 350;

/**
 * The left menu's state. It is not saved: the menu is there each time Consilium starts.
 * `out` is only for `hover`: whether the menu is slid out right now.
 */
export function useSideMenu(menu: { current: HTMLElement | null }) {
  const [mode, setMode] = useState<MenuMode>("shown");
  const [out, setOut] = useState(false);
  const change = useCallback((next: MenuMode) => { setMode(next); setOut(false); }, []);

  useEffect(() => {
    if (mode !== "hover" || !out) return;
    let timer: number | undefined;
    const stay = () => { window.clearTimeout(timer); timer = undefined; };
    const leave = () => {
      timer ??= window.setTimeout(() => {
        timer = undefined;
        // Someone renaming a chat or typing in the menu still needs it.
        if (!menu.current?.querySelector("input:focus, textarea:focus, select:focus")) setOut(false);
      }, LEAVE_MS);
    };
    // Only the chat counts as "away": lists and dialogs the menu opened lie outside it, and
    // reaching for one of those must not take the menu with it.
    const move = (event: PointerEvent) => {
      const at = event.target instanceof Element ? event.target : null;
      if (at?.closest(".main")) leave(); else stay();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // The first Escape is for the dialog, or the list opened from the menu.
      if (!document.querySelector("[aria-modal=true]") && !menu.current?.querySelector('[aria-haspopup][aria-expanded="true"]')) setOut(false);
    };
    document.addEventListener("pointermove", move);
    document.documentElement.addEventListener("pointerleave", leave);
    document.addEventListener("keydown", key);
    return () => {
      stay();
      document.removeEventListener("pointermove", move);
      document.documentElement.removeEventListener("pointerleave", leave);
      document.removeEventListener("keydown", key);
    };
  }, [mode, out, menu]);

  return { mode, out, change, slideOut: useCallback(() => setOut(true), []) };
}

export type SideMenu = ReturnType<typeof useSideMenu>;

/** The two buttons at the top of the menu. */
export function MenuButtons({ menu }: { menu: SideMenu }) {
  const hover = menu.mode === "hover";
  return (
    <div className="menu-buttons">
      <button type="button" className="btn ghost small-btn" onClick={() => menu.change("hidden")}
        title="Hide this menu until you press Menu, at the top left of the chat">
        Hide
      </button>
      <button type="button" className={`btn ghost small-btn${hover ? " on" : ""}`} aria-pressed={hover}
        onClick={() => menu.change(hover ? "shown" : "hover")}
        title={hover ? "Keep this menu open" : "Hide this menu, and slide it out when the mouse touches the left edge"}>
        {hover ? "Auto-hide on" : "Auto-hide"}
      </button>
    </div>
  );
}

/** Brings the menu back: a named button, and in `hover` also the left edge of the window. */
export function MenuReturn({ menu }: { menu: SideMenu }) {
  if (menu.mode === "shown") return null;
  return (
    <>
      <button type="button" className="btn small-btn menu-return" aria-expanded={menu.mode === "hover" && menu.out}
        onClick={() => (menu.mode === "hover" ? menu.slideOut() : menu.change("shown"))}
        title={menu.mode === "hover" ? "Slide the menu out (or move the mouse to the left edge)" : "Bring the left menu back"}>
        ☰ Menu
      </button>
      {menu.mode === "hover" && !menu.out && <div className="menu-edge" aria-hidden="true" onPointerEnter={menu.slideOut} />}
    </>
  );
}
