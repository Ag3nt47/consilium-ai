import type { Skill } from "../skill-vault/api";

export type Selection = Record<string, string>;
export type SkillChange = { agent: string; act: "skills"; skills: Selection } | { agent: string; act: "reset-skills" };
export function availableSkills(skills: Skill[]): Skill[];
export function currentChoices(skills: Skill[], saved: Selection | null): Skill[];
export function skillChange(agent: string, restricted: boolean, chosen: Skill[]): SkillChange;
