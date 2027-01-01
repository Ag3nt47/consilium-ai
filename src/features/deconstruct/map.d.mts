export interface MapFile { path: string; language: string; bytes: number; lines: number; hash: string; uses?: string[]; packages?: string[]; missing?: string[]; beside?: string[] }
export interface MapPart { id: string; role: string; language: string; files: string[]; lines: number; entries: string[]; packages: string[]; level: number }
export interface MapLink { from: string; to: string; count: number; examples: string[] }
export interface MapPackage { name: string; version: string; kind: string; dev: boolean; manifest: string }
export interface ProjectMap {
  id: string; name: string; conversation: string; made_at: number; goal: string;
  source: { kind: string; label: string; root: string; commit: string | null };
  licence: string | null; files: MapFile[]; parts: MapPart[]; links: MapLink[]; circles: string[][]; packages: MapPackage[]; unlisted: string[];
  commands: { name: string; run: string; from: string }[];
  skipped: { secret: number; too_big: number; not_text: number; links: number; folders?: string[]; stopped: string | null };
  not_followed: string[]; cautions: string[];
}
export interface Plan {
  id: string; name: string; goal: string;
  stages: { part: string; role: string; chosen: boolean; files: string[]; of: number; lines: number; uses: string[] }[];
  files: string[]; bytes: number; packages: MapPackage[]; unlisted: string[]; along: string[]; changed: string[]; missing: string[]; beside: string[]; digest: string;
  images: Record<string, { bytes: number; hash: string }>;
}
export interface CommandMap {
  text: string; intent: string; effect: string; cautions: string[];
  steps: { text: string; program: string; does: string; effect: string; after: string; options: string[]; on: string[]; notes: string[] }[];
}
export function graphOf(map: ProjectMap, roles?: ReadonlySet<string>): { nodes: { id: string; label: string; detail: string; tone: "plain" | "info" | "warn" | "off" }[]; edges: { from: string; to: string; label: string }[] };
export function needs(map: ProjectMap, id: string): { uses: MapLink[]; usedBy: MapLink[] };
export function leftOut(map: ProjectMap): string[];
export function usedPackages(map: ProjectMap): (MapPackage & { parts: string[] })[];
export function effectTone(effect: string): "plain" | "good" | "info" | "warn" | "bad" | "off";
