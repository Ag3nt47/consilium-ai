export function createDrawingLoop(options: {
  move: () => boolean;
  render: () => void;
  everyMs?: number;
  request?: (step: (now: number) => void) => number;
  cancel?: (frame: number) => void;
}): { show(visible: boolean): void; redraw(): void; stop(): void };
