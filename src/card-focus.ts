import { createContext, useLayoutEffect, useMemo, useSyncExternalStore } from "react";
import type { CardHud } from "./card-hud.mjs";
import "./card-focus.css";

type Target = (key: string) => {
  "data-hud-focus"?: boolean;
  onMouseEnter?: () => void;
  onMouseLeave?: () => void;
  onFocus?: () => void;
  onBlur?: () => void;
};
const inactive: Target = () => ({});
const ignore = () => () => {};
export const CardFocus = createContext<Target>(inactive);

/** Pass only a settled pointer or keyboard focus. A HUD highlight never moves DOM focus. */
export function useCardFocus(hud: CardHud, conversation: string | null, id: string, version: number): Target {
  const focused = useSyncExternalStore(conversation ? hud.subscribeFocus : ignore,
    () => conversation ? hud.focused(conversation, id, version) : null);
  const pointer = useMemo(() => {
    if (!conversation) return null;
    const owner = conversation;
    let timer: number | undefined;
    let pointed: string | null = null;
    let hovered: string | null = null;
    let keyboard: string | null = null;
    function clear() {
      window.clearTimeout(timer);
      if (pointed) hud.point(owner, id, version, pointed, false);
      pointed = null;
    }
    function move(key: string | null) {
      window.clearTimeout(timer);
      if (pointed === key) return;
      if (!key) return clear();
      timer = window.setTimeout(() => {
        if (hud.point(owner, id, version, key, true)) pointed = key;
      }, 80);
    }
    return {
      clear,
      target: (key: string) => ({
        onMouseEnter: () => { hovered = key; move(key); },
        onMouseLeave: () => { hovered = null; move(keyboard); },
        onFocus: () => { keyboard = key; move(key); },
        onBlur: () => { keyboard = null; move(hovered); },
      }),
    };
  }, [hud, conversation, id, version]);
  useLayoutEffect(() => pointer?.clear, [pointer]);
  return pointer ? (key) => ({ ...pointer.target(key), "data-hud-focus": key === focused || undefined }) : inactive;
}
