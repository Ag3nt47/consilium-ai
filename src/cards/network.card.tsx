import { useMemo, useState } from "react";
import { Graph } from "../features/kit";
import type { CardBodyProps, NetworkData } from "./index.mjs";
import "./extra.css";

export default function NetworkCard({ data, title }: CardBodyProps<NetworkData>) {
  const [chosen, setChosen] = useState<string | null>(null);
  const nodes = useMemo(() => data.nodes.map(({ id, label, note, tone }) => ({ id, label, detail: note || undefined, tone })), [data]);
  const name = useMemo(() => new Map(data.nodes.map((node) => [node.id, node.label])), [data]);
  const node = data.nodes.find((one) => one.id === chosen);
  return (
    <div className="card-network">
      <Graph label={title} nodes={nodes} edges={data.edges} selected={chosen} onSelect={setChosen} />
      <div className="card-network-node" aria-live="polite">{node ? <>
        <b>{node.label}</b>{node.note && <span>{node.note}</span>}
        <small>{data.edges.filter((edge) => edge.from === chosen || edge.to === chosen).map((edge) => `${name.get(edge.from)} ${edge.label || "→"} ${name.get(edge.to)}`).join(" · ") || "Joined to nothing."}</small>
      </> : <small>Click one to see what it is joined to.</small>}</div>
    </div>
  );
}
