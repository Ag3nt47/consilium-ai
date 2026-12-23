export function heightToRemember(blockSize: number | undefined): string | null;
export function rememberCardHeights(
  list: HTMLElement,
  observers?: { ResizeObserver?: typeof ResizeObserver; MutationObserver?: typeof MutationObserver },
): () => void;
