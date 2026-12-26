import { api } from "./api";

/** The switch for whether local models that can think before they answer do so. */
export function LocalThinkingSwitch({ on, onSaved, onError }: {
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
            api.setLocalThinking(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Let local AIs think before they answer
      </label>
      <p className="muted small">
        Some local models (Qwen3, DeepSeek-R1) write out their reasoning before each answer, which can take most of the time. Turn
        this off to ask for the answer at once. Models that cannot skip it carry on as before. Compare both ways in Show the work
        log, under Local AIs.
      </p>
    </>
  );
}
