export const HOVER_OPEN_MS: number;
export const HOVER_CLOSE_MS: number;
export interface HoverExpandHost<Box> {
  isOpen(box: Box): boolean;
  setOpen(box: Box, open: boolean): void;
  later(run: () => void, ms: number): unknown;
  cancel(timer: unknown): void;
}
export interface HoverExpand<Box> {
  move(box: Box | null): void;
  click(box: Box): boolean;
  stop(): void;
}
export function createHoverExpand<Box>(host: HoverExpandHost<Box>): HoverExpand<Box>;
