/** Nonempty, visible Word body paragraphs in document order. Rejects invalid or oversized packages. */
export function wordParagraphs(bytes: Uint8Array): Promise<string[]>;
