export type MaterialFormat = "html" | "svg" | "markdown" | "json" | "text" | "link";

export interface MaterialDocument {
  version: 1;
  title: string;
  format: MaterialFormat;
  content: string;
  height: number;
  filename: string;
}

export type MaterialParseResult =
  | { ok: true; material: MaterialDocument }
  | { ok: false; error: string };

export const MATERIAL_LANGUAGES: Set<string>;
export const MAX_MATERIAL_BYTES: number;
export function isMaterialLanguage(language: string): boolean;
export function parseMaterial(source: string): MaterialParseResult;
export function materialPreviewDocument(material: MaterialDocument): string;
export function materialDownload(material: MaterialDocument): { filename: string; mime: string; content: string };
