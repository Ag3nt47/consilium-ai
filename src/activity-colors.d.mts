export interface ActivityColorGroup { id: string; label: string; color: string; kinds: string[] }
export const ACTIVITY_COLOR_GROUPS: ActivityColorGroup[];
export function activityColorGroup(kind: string | null | undefined, label?: string): ActivityColorGroup;
export function activityLegendText(): string;
