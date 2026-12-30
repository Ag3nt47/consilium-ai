import type { CSSProperties } from "react";
import { num } from "../fmt";
import type { CardBodyProps, HeatmapData } from "./index.mjs";
import { range } from "./heatmap.mjs";
import "./extra.css";

export default function HeatmapCard({ data }: CardBodyProps<HeatmapData>) {
  const { low, high, part } = range(data), wide = data.columns.length > 12;
  return (
    <div className="card-heat">
      <div className="card-heat-scroll"><table>
        {data.caption && <caption>{data.caption}</caption>}
        <thead><tr><td />{data.columns.map((name, at) => <th key={at} scope="col">{name}</th>)}</tr></thead>
        <tbody>{data.rows.map((row, at) => (
          <tr key={at}><th scope="row">{row.label}</th>{row.values.map((value, column) => (
            <td key={column} data-strong={value !== null && part(value) > 0.65 ? "" : undefined} data-none={value === null ? "" : undefined} style={value === null ? undefined : { "--part": `${Math.round(8 + 84 * part(value))}%` } as CSSProperties}
              title={`${row.label}, ${data.columns[column]}: ${value === null ? "nothing" : `${num(value)}${data.unit ? ` ${data.unit}` : ""}`}`}>
              <span className={wide ? "visually-hidden" : undefined}>{value === null ? "" : num(value)}</span></td>
          ))}</tr>
        ))}</tbody>
      </table></div>
      <div className="card-heat-key"><span>{num(low)}</span><i aria-hidden="true" /><span>{num(high)}{data.unit ? ` ${data.unit}` : ""}</span></div>
    </div>
  );
}
