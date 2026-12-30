export type Kind =
  | { is: "any" | "null" | "text" | "number" | "integer" | "boolean" }
  | { is: "choice"; of: unknown[] }
  | { is: "list"; of: Kind }
  | { is: "object"; fields: { name: string; required: boolean; about: string; kind: Kind }[]; more: Kind | null }
  | { is: "named"; name: string }
  | { is: "either" | "all"; of: Kind[] };
export interface Param { name: string; place: "path" | "query" | "header"; required: boolean; about: string; kind: Kind }
export interface Operation { id: string; method: string; path: string; about: string; params: Param[]; body: { required: boolean; kind: Kind } | null; answer: Kind | null }
export interface Api {
  title: string;
  servers: string[];
  sign: { is: "none" | "bearer" } | { is: "header" | "query"; name: string };
  types: Record<string, Kind>;
  operations: Operation[];
  left_out: string[];
}
export const MARK: string;
export function typescript(api: Api, base: string): string;
export function python(api: Api, base: string): string;
export const LANGUAGES: { id: "typescript" | "python"; label: string; make: (api: Api, base: string) => string }[];
