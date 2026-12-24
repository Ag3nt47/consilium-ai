export type PreviewScheme = "native" | "app" | "light" | "dark";
export const PREVIEW_SCHEMES: readonly PreviewScheme[];
export const PREVIEW_SCHEME_KEY: string;
export const PREVIEW_SCHEME_LABELS: Record<PreviewScheme, string>;
export function readPreviewScheme(stored: unknown): PreviewScheme;
export function nextPreviewScheme(current: unknown): PreviewScheme;
export function previewColorScheme(choice: unknown, appScheme: string): "light dark" | "light" | "dark";
