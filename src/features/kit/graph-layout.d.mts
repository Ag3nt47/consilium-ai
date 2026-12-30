export interface GraphNodeId { id: string }
export interface GraphEdge { from: string; to: string; label?: string }
export interface PlacedNode { id: string; rank: number; x: number; y: number; width: number; height: number }
export interface LaidGraph { width: number; height: number; nodes: PlacedNode[]; edges: (GraphEdge & { d: string; back: boolean })[] }
export function layoutGraph(nodes: readonly GraphNodeId[], edges: readonly GraphEdge[], size?: { width?: number; height?: number; across?: number; down?: number }): LaidGraph;
export function nextNode(key: string, at: string | null, laid: LaidGraph): string | null;
