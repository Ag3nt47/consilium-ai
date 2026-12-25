import { api } from "./api";

/**
 * The switch for replies in a fixed shape, shown with the other local-AI settings. Off unless
 * turned on: whether it helps depends on the model, so the text says how to find out.
 */
export function LocalShapedRepliesSwitch({ on, onSaved, onError }: {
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
            api.setLocalShapedReplies(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Hold local AIs to a fixed reply shape (experimental)
      </label>
      <p className="muted small">
        Off unless you turn it on. Consilium asks the model's server (Ollama, llama.cpp or LM Studio) to accept only a reply with an
        answer, at most one command and any task changes, then shows it as an ordinary message. Commands need the same approval as
        before. Models that think before answering, and requests about cards, pictures or tools, still reply in plain text. It may
        help one model and slow another: compare a few days with and without it in Show the work log, under Local AIs.
      </p>
    </>
  );
}
