export interface PhoneRequest {
  id: string;
  target: "terminal" | "vscode" | "dashboard";
  expires_ms: number;
}
export function launchQuestion(request: PhoneRequest | null, now: number): string | null;
export function answerLaunch(item: PhoneRequest, approve: boolean,
  read: () => Promise<PhoneRequest | null>, current: () => boolean,
  decide: (answer: { id: string; approve: boolean }) => Promise<string>, now?: () => number): Promise<string | null>;
