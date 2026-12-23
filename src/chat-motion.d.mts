export const SMOOTH_CHAT_FOLLOW_MS: number;

export function chatGlideStep(top: number, end: number, frameMs: number): number;

export function chatMotionEnabled(
  effects: boolean,
  adaptiveMode: string,
  reducedMotion: boolean,
): boolean;

export function chatScrollBehavior(enabled: boolean): ScrollBehavior;

export function chatAtEnd(element: Pick<HTMLElement, "scrollHeight" | "scrollTop" | "clientHeight">): boolean;

export function jumpToLatestShown(atEnd: boolean, following: boolean): boolean;

export function scrollChatToEnd(
  element: Pick<HTMLElement, "scrollHeight" | "scrollTo">,
  behavior: ScrollBehavior,
): void;
