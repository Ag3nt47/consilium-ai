import ledger from "../docs/UPGRADE_STATUS.md?raw";
import selfMaintenancePlan from "../docs/SELF_MAINTENANCE_PLAN.md?raw";
import { parseUpgradeFollowUps, parseUpgradeProgress } from "./upgrade-progress.mjs";

const documents = parseUpgradeProgress(ledger);
const followUps = parseUpgradeFollowUps(ledger);

export default function UpgradeProgress() {
  return (
    <details className="small">
      <summary>Upgrade document progress</summary>
      <p className="muted">Status from this build. Percentages show the share of feasible checklist items in each status. In-progress items include partially verified work.</p>
      <table className="usage-table">
        <thead>
          <tr>
            <th scope="col">Document</th>
            <th scope="col">Verified complete</th>
            <th scope="col">In progress</th>
          </tr>
        </thead>
        <tbody>
          {documents.map(({ number, title, done, total, active, percentage, activePercentage }) => (
            <tr key={number}>
              <th scope="row">{title}</th>
              <td>{percentage}% ({done}/{total})</td>
              <td>{activePercentage}% ({active}/{total})</td>
            </tr>
          ))}
        </tbody>
      </table>
      {followUps.length > 0 && (
        <details className="small upgrade-plan">
          <summary>Follow-up tasks ({followUps.length})</summary>
          <div className="upgrade-plan-document">
            <p className="muted">These tasks are tracked separately from the documents above.</p>
            <ul>
              {followUps.map(({ title, status }, index) => (
                <li key={index}>{title} · <strong>{status}</strong></li>
              ))}
            </ul>
          </div>
        </details>
      )}
      <details className="small upgrade-plan">
        <summary>Partly built · Autonomous self-maintenance and local continuation</summary>
        <div className="upgrade-plan-document">
          {selfMaintenancePlan.trim().split(/\r?\n\r?\n/).map((block, index) => (
            block.startsWith("# ") ? <h3 key={index}>{block.slice(2)}</h3>
              : block.startsWith("## ") ? <h4 key={index}>{block.slice(3)}</h4>
              : block.startsWith("- ") ? <ul key={index}>{block.split(/\r?\n/).map((line, i) => <li key={i}>{line.replace(/^- /, "")}</li>)}</ul>
              : <p key={index}>{block}</p>
          ))}
        </div>
      </details>
    </details>
  );
}
