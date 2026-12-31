import { useState, type CSSProperties } from "react";
import { activityLegendText } from "./activity-colors.mjs";
import { emptyFeed, isCurrent, nextFeed, type ActivityLine } from "./activity-feed.mjs";
import { TypedText } from "./typed";
import "./activity-feed.css";

/** What the working AIs are doing, newest at the bottom. Give it `key={conversation}`. */
export function ActivityFeed({ lines, round }: { lines: ActivityLine[]; round: string | null }) {
  const [feed, setFeed] = useState(() => nextFeed(emptyFeed, lines));
  // Worked out while drawing, so a new line never shows a frame late.
  const now = nextFeed(feed, lines);
  if (now !== feed) setFeed(now);

  const everyone = lines.map((line) => `${line.name} · ${now.last[line.key]}${line.percent != null ? ` · ${line.percent}%` : ""}`);
  return (
    <>
      <div className="thinking-text" tabIndex={0} role="region" aria-label="AI activity">
        {now.rows.length > 0 ? (
          <div className="activity-lines" role="log">
            {now.rows.map((row) => (
              <span
                key={row.id}
                className={`activity-line${isCurrent(now, row) ? "" : " past"}`}
                style={{ "--activity": row.group.color } as CSSProperties}
                title={`${row.name} · ${row.group.label} · ${row.text}`}
              >
                <span className="visually-hidden">{row.name} · {row.text}</span>
                <span className="activity-agent" aria-hidden="true" style={{ color: row.nameColor }}>{row.name}</span>
                <span aria-hidden="true">·</span>
                <span className="activity-task" aria-hidden="true"><TypedText text={row.text} enabled /></span>
                {row.percent != null && <span className="activity-percent" aria-hidden="true">{row.percent}%</span>}
              </span>
            ))}
          </div>
        ) : (
          <span role="status"><span className="visually-hidden">Working</span><span aria-hidden="true"><TypedText text="Working" enabled /></span></span>
        )}
      </div>
      {/* Three lines cannot hold every AI, so the heading counts them and lists them all on hover. */}
      <div className="thinking-title" title={[...everyone, "", `Colors: ${activityLegendText()}`].join("\n")}>
        Explainability
        {(lines.length > 1 || round) && <span className="thinking-count">{[lines.length > 1 && `${lines.length} working`, round].filter(Boolean).join(" · ")}</span>}
      </div>
    </>
  );
}
