import { useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { Tone } from "./Badge";
import { layoutGraph, nextNode, type GraphEdge } from "./graph-layout.mjs";

export interface GraphNode {
  id: string;
  label: string;
  /** A few words under the label. */
  detail?: string;
  tone?: Tone;
  /** An AI's own colour (participantColor), when the node belongs to one. */
  color?: string;
}

const WIDTH = 148, HEIGHT = 40, EDGE = 10;
/** As much of a name as its box holds; the whole of it is in the title. */
const fit = (text: string, most: number) => (text.length > most ? `${text.slice(0, most - 1).trimEnd()}…` : text);

/**
 * A small graph, left to right along its arrows. It is one stop for Tab; inside it the arrow keys
 * follow the lines and Enter chooses. A screen reader is told each node with what it leads to.
 */
export function Graph({ label, nodes, edges, selected = null, onSelect }: {
  label: string; nodes: readonly GraphNode[]; edges: readonly GraphEdge[]; selected?: string | null; onSelect?: (id: string) => void;
}) {
  const laid = useMemo(() => layoutGraph(nodes, edges, { width: WIDTH, height: HEIGHT }), [nodes, edges]);
  const [at, setAt] = useState<string | null>(null);
  const arrow = useId(), drawing = useRef<SVGSVGElement>(null);
  const named = new Map(nodes.map((node) => [node.id, node]));
  const stop = (at && named.has(at) ? at : selected && named.has(selected) ? selected : nodes[0]?.id) ?? null;
  const move = (event: KeyboardEvent) => {
    if ((event.key === "Enter" || event.key === " ") && stop && onSelect) { event.preventDefault(); onSelect(stop); return; }
    const next = event.key.startsWith("Arrow") ? nextNode(event.key, stop, laid) : null;
    if (!next) return;
    event.preventDefault();
    setAt(next);
    drawing.current?.querySelector<SVGGElement>(`[data-node="${CSS.escape(next)}"]`)?.focus();
  };
  if (!nodes.length) return null;
  return (
    <div className="kit kit-graph" role="group" aria-label={label}>
      <svg ref={drawing} width={laid.width + EDGE * 2} height={laid.height + EDGE * 2} viewBox={`${-EDGE} ${-EDGE} ${laid.width + EDGE * 2} ${laid.height + EDGE * 2}`} onKeyDown={move}>
        <defs><marker id={arrow} viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 8 4 0 8z" /></marker></defs>
        {laid.edges.map((edge, index) => (
          <path key={index} className="kit-graph-edge" d={edge.d} markerEnd={`url(#${arrow})`} data-near={edge.from === stop || edge.to === stop || undefined}>
            {edge.label && <title>{edge.label}</title>}
          </path>
        ))}
        {laid.nodes.map((box) => {
          const node = named.get(box.id)!, leads = laid.edges.filter((edge) => edge.from === box.id).map((edge) => named.get(edge.to)?.label);
          return (
            <g key={box.id} className="kit-graph-node" data-node={box.id} data-tone={node.tone ?? "plain"} transform={`translate(${box.x} ${box.y})`}
              role={onSelect ? "button" : "img"} aria-pressed={onSelect ? selected === box.id : undefined} tabIndex={box.id === stop ? 0 : -1}
              aria-label={[node.label, node.detail, leads.length ? `leads to ${leads.join(", ")}` : ""].filter(Boolean).join(", ")}
              onFocus={() => setAt(box.id)} onClick={() => { setAt(box.id); onSelect?.(box.id); }} data-selected={selected === box.id || undefined}>
              <title>{node.detail ? `${node.label}: ${node.detail}` : node.label}</title>
              <rect width={box.width} height={box.height} />
              <rect className="kit-graph-edge-mark" width="3" height={box.height} style={node.color ? { fill: node.color } : undefined} />
              <text x="12" y={node.detail ? 17 : 24.5}>{fit(node.label, 19)}</text>
              {node.detail && <text className="kit-graph-detail" x="12" y="31">{fit(node.detail, 22)}</text>}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
