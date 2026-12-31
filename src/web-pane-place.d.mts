export function webPanePlace(
  rect: { left: number; top: number; width: number; height: number },
  viewport: { width: number; height: number },
  uncovered: (x: number, y: number) => boolean,
): { x: number; y: number; width: number; height: number; viewport: number } | null;

export type WebPaneNoticeKind = "blocked" | "download" | "saved" | "download-cancelled" | "download-failed";
export function webPaneNotice(kind: WebPaneNoticeKind, detail: string): string;
