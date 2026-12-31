export interface SkillResult {
  provider: string;
  title: string;
  summary: string;
  color?: string;
  rows: { label: string; value: string }[];
  raw: string;
}

export function skillResult(event: {
  sender: string; kind: string; text: string; trigger?: string | null;
  via?: string | null; source_event?: string | null;
}): SkillResult | null;
