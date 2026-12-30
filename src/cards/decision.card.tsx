import { useState } from "react";
import type { CardBodyProps, DecisionData } from "./index.mjs";
import { ranked } from "./decision.mjs";
import "./extra.css";

export default function DecisionCard({ data, answer, locked, send }: CardBodyProps<DecisionData>) {
  const own = Object.fromEntries(data.criteria.map((one) => [one.id, one.weight]));
  const [set, setWeights] = useState<Record<string, number>>(own);
  const weights = (answer?.payload.weights as Record<string, number> | undefined) ?? set;
  const order = ranked(data, weights), chosen = answer?.payload.option, done = Boolean(answer) || locked;
  return (
    <div className="card-decision">
      <div className="genui-ask">{data.question}</div>
      <div className="card-weights" role="group" aria-label="How much each thing matters">
        {data.criteria.map(({ id, label }) => (
          <label key={id}><span>{label}</span><input type="range" min={0} max={10} step={1} value={weights[id] ?? 0} disabled={done} onChange={(event) => setWeights({ ...weights, [id]: event.target.valueAsNumber })} /><output>{weights[id] ?? 0}</output></label>
        ))}
      </div>
      <ol aria-label="Options, best first">
        {order.map(({ option, score }) => (
          <li key={option.id} data-chosen={chosen === option.id || undefined}>
            <div><b>{option.label}</b> <span className="card-score">{score.toFixed(1)}</span>{option.note && <small>{option.note}</small>}
              <i aria-hidden="true"><i style={{ width: `${score * 10}%` }} /></i>
              <small>{data.criteria.map((one) => `${one.label} ${option.scores[one.id]}`).join(" · ")}</small></div>
            {!done && <button type="button" className="btn small-btn" onClick={() => void send("choose", { option: option.id, weights })}>Choose</button>}
            {chosen === option.id && <span className="genui-answered">You chose this.</span>}
          </li>
        ))}
      </ol>
    </div>
  );
}
