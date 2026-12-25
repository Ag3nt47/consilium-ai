import { api } from "./api";

/** The switch for explaining features to the AIs only when they are needed (src-tauri/src/guides.rs). */
export function GuidesSwitch({ on, onSaved, onError }: {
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
            api.setGuidesOnDemand(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Explain features to cloud AIs only when needed (uses fewer tokens)
      </label>
      <p className="muted small">
        On unless you turn it off. Every cloud AI gets a short list of what Consilium can show and do, and the full instructions
        for what the conversation is about. It can ask for any other and answers in the same turn. If an AI stops offering cards or
        windows where you want them, turn this off: every request then explains everything, as before.
      </p>
    </>
  );
}
