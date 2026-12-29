import type { SkillResult } from "./skill-result.mjs";
import "./mcp.css";

export function SkillResultCard({ card }: { card: SkillResult }) {
  return (
    <article className="skill-result" aria-label={card.provider}>
      <div className="skill-provider">{card.provider}</div>
      <strong>{card.color && <span aria-hidden="true" className="skill-swatch" style={{ backgroundColor: card.color }} />}{card.title}</strong>
      <p>{card.summary}</p>
      {card.rows.length > 0 && <dl>
        {card.rows.map(({ label, value }, index) => (
          <div key={index}><dt>{label}</dt><dd>{value}</dd></div>
        ))}
      </dl>}
      <details><summary>Tool output</summary><pre className="mcp-log">{card.raw}</pre></details>
    </article>
  );
}
