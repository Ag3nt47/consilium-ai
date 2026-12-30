import type { Tone } from "../kit";
import type { TileState } from "../tiles.mjs";
import type { Peer, View } from "./api";
export function protection(peer: Peer, on: boolean): { tone: Tone; text: string; note: string };
export function tileState(view: View): TileState | null;
