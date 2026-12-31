export type BlueModel = { id: string; name: string; source: string; description: string };
export const blueModels: BlueModel[];
export function blueModel(tag?: string | null): BlueModel | undefined;
