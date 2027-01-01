export interface SceneLinkStatus { state: "absent" | "connecting" | "ready" | "refused"; hud: boolean; reason: string }
export interface SceneSocket {
  readonly readyState?: number;
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: (() => void) | null;
  onerror: (() => void) | null;
  send(text: string): void;
  close(): void;
}
export interface SceneLink {
  start(): void;
  stop(): void;
  retry(): void;
  status(): SceneLinkStatus;
  send(message: object): boolean;
}
export const SCENE_BUS_URL: string;
export function createSceneLink(options: {
  readBus: () => Promise<{ url: string; token: string } | null>;
  openSocket: (url: string) => SceneSocket;
  onChange?: (status: SceneLinkStatus) => void;
  onMessage?: (frame: Record<string, unknown>) => void;
  clientId?: string;
  timers?: { setTimeout: (run: () => void, ms: number) => unknown; clearTimeout: (handle: any) => void };
}): SceneLink;
