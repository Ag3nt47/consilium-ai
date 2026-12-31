import type { Attachment, ChatEvent } from "../../api";
export interface Size { width: number; height: number; scale: number }
export interface Mark { x: number; y: number; text: string }
export interface Page { id: string; who: string; html: string }
export interface Screen { picture: Attachment; pages: Page[] }
export function lockedPage(html: string): string;
export function buildRequest(size: Size & { notes: string }): string;
export function fixRequest(marks: readonly Mark[], size: Size): string;
export function screens(events: readonly Pick<ChatEvent, "id" | "kind" | "sender" | "text" | "attachments">[]): Screen[];
export function moved(spot: { x: number; y: number }, key: string, far: boolean): { x: number; y: number } | null;
