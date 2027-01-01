import type { ChatEvent } from "./api";

interface Scope { events: ChatEvent[]; conversation: string; local: string; peer: string }
export interface AuditComparison { matching: number; proofIds: number; proofDetails: number; changed: number[]; missing: number[]; onlyThere: number }
export const MAX_RECEIPT_CHARS: number;
export function createAuditReceipt(scope: Scope): Promise<string>;
export function compareAuditReceipt(scope: Scope, text: string): Promise<AuditComparison>;
