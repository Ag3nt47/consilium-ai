import { api } from "./api";
import "./local-work-log.css";

/**
 * The switch for the local work log, shown with the other local-AI settings. The log is on
 * unless it is turned off here, so the text says where it is kept and that it goes nowhere.
 */
export function LocalWorkLogSwitch({ on, onSaved, onError }: {
  on: boolean;
  onSaved: (on: boolean) => void;
  onError: (message: string) => void;
}) {
  return (
    <>
      <label className="toggle">
        <input
          type="checkbox"
          checked={on}
          onChange={(event) => {
            const next = event.target.checked;
            api.setLocalWorkLog(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Keep a work log for local AIs
      </label>
      <p className="muted small">
        On unless you turn it off. Each turn a local AI takes adds one line to <code>logs/local-work.jsonl</code> in Consilium's data
        folder: the model, the start of the request, how long it took, any thinking the model gave, and what Consilium sent back or
        held. Keys and tokens are masked, and no prompt is saved whole. The log stays on this computer: it is never sent to an AI,
        never synced to a linked computer, and not part of any export. To read it, open Local AIs below the Council and choose Show
        the work log.
      </p>
    </>
  );
}
