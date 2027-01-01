export interface TemplateAsk { id: string; label: string; placeholder: string; needed?: boolean; choices?: string[] }
export interface ProjectTemplate { id: string; name: string; hint: string; folder?: boolean; asks: TemplateAsk[] }
export const PROJECT_TEMPLATES: ProjectTemplate[];
export function firstAnswers(template: ProjectTemplate): Record<string, string>;
export function missionFrom(template: ProjectTemplate, answers: Record<string, string>, folder: boolean): { goal: string; conditions: string } | null;
export function templateSteps(goal: string): Array<{ task: string; goal: string; conditions: string }>;
