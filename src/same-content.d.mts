export function sameContent(a: unknown, b: unknown, depth?: number): boolean;
export function keepSame<T>(previous: T, next: T): T;
export function sameProps<P extends object>(previous: P, next: P, byContent?: readonly (keyof P & string)[]): boolean;
