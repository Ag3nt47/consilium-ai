import type { ProjectFolder } from "./api";

export function commonProjectRoot(paths: string[]): string | null;
export function projectUpdatePrompt(projects: ProjectFolder[], all?: boolean): string;
