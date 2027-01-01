export interface DocumentPassage {
  name: string;
  kind: "page" | "paragraph";
  number: number;
  offset: number;
  text: string;
}
export function checkDocuments(files: Pick<File, "name" | "size">[]): void;
export function passages(name: string, blocks: string[]): DocumentPassage[];
export function findDocuments(rows: DocumentPassage[], query: string): DocumentPassage[];
export function documentCitation(row: DocumentPassage): string;
export function documentQuote(row: DocumentPassage): string;
