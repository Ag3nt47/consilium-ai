export interface AutoRunBoxPlace {
  right: number;
  bottom: number;
  maxHeight: number;
  link: number | null;
}
export function autoRunBoxPlace(
  anchor: { right: number; top: number },
  viewport: { width: number; height: number },
): AutoRunBoxPlace;
