import ledger from "../docs/UPGRADE_STATUS.md?raw";
import selfMaintenancePlan from "../docs/SELF_MAINTENANCE_PLAN.md?raw";
import { UpgradeQueue } from "./UpgradeQueue";
import { parseUpgradeFollowUps, parseUpgradeProgress, upgradeTotals } from "./upgrade-progress.mjs";

const documents = parseUpgradeProgress(ledger);
const remaining = documents.reduce((count, doc) => count + doc.remaining.length, 0);
const followUps = parseUpgradeFollowUps(ledger);

const totals = upgradeTotals(documents);

export default function UpgradeProgress({ conversation }: { conversation: string | null }) {
  return (
    <details className="small">
      <summary>Upgrade document progress</summary>
      <p><strong>{totals.verified} of {totals.total} verified</strong> · {remaining} remaining</p>
      <p className="muted">{totals.partial} partly verified · {totals.building} in progress · {totals.next} next · {totals.later} later. The table groups partially verified work with work in progress. Counts reflect this build.</p>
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
      <details className="small upgrade-plan">
        <summary>Remaining upgrade tasks ({remaining})</summary>
        <p className="muted">Open a document or use Settings search to find a task. Some tasks only need verification on a device.</p>
        {documents.filter((doc) => doc.remaining.length).map((doc) => (
          <UpgradeQueue key={doc.number} doc={doc} conversation={conversation} />
        ))}
      </details>
      {followUps.length > 0 && (
        <details className="small upgrade-plan">
          <summary>Follow-up tasks ({followUps.length})</summary>
          <div className="upgrade-plan-document">
            <p className="muted">These tasks are tracked separately from the documents above.</p>
            <ul>
              {followUps.map(({ title, status }, index) => (
                <li key={index}><h4>{title} · {status}</h4></li>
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
