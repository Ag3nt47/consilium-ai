export const CARD_WRITING_STEP_MS: number;
export const HINT_WRITING_DELAY_MS: number;
export const NETRUNNER_LINE_MS: number;
export const NETRUNNER_BOX_MS: number;
export const NETRUNNER_CONTENT_START_MS: number;
export function netrunnerNestedWritingDelay(order: number): number;
export function commonWritingPrefix(shown: string, text: string): string;
export function nextCardWritingFrame(shown: string, text: string): string;
export function cardWritingFrames(text: string): string[];
