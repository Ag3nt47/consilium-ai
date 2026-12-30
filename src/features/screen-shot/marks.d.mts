export interface Point { x: number; y: number }
export interface Part extends Point { width: number; height: number }
export interface Edit { kind: "cut" | "cover" | "mark"; part: Part }
export function partOf(a: Point, b: Point, width: number, height: number): Part;
export function nudge(part: Part, key: string, size: boolean, width: number, height: number): Part;
export function isSlip(part: Part): boolean;
export function result(edits: readonly Edit[], width: number, height: number): { cut: Part; painted: Edit[] };
export function paint(context: CanvasRenderingContext2D, image: CanvasImageSource, edits: readonly Edit[], width: number, height: number): void;
