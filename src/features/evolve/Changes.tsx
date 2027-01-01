import { useEffect, useRef, useState } from "react";
import { SideBySide } from "../../SideBySide";
import { sentence } from "../backend";
import { Dialog } from "../kit/Dialog";
import { diffProblem, requestReviewedMerge, type ReviewDiff } from "./diff-review.mjs";

interface ChangeProps {
  title: string;
  commit: string;
  read: () => Promise<ReviewDiff>;
  askMerge?: () => Promise<unknown>;
  onRequested: () => void;
}

/** Both views read the branch on demand. The parent keys this component by run and commit. */
export function Changes({ title, commit, read, askMerge, onRequested }: ChangeProps) {
  const [found, setFound] = useState<ReviewDiff | string | null>(null);
  const [review, setReview] = useState(false);
  const [raw, setRaw] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current++; }, []);

  const close = () => {
    if (busy) return;
    generation.current++;
    setReview(false);
    setFound(null);
    setError("");
  };
  const look = (focus: boolean) => {
    if (!focus && found !== null) { close(); return; }
    const mine = ++generation.current;
    setReview(focus);
    setRaw(false);
    setFound("Reading…");
    read().then((diff) => { if (generation.current === mine) setFound(diff); },
      (why) => { if (generation.current === mine) setFound(sentence(why)); });
  };
  const diff = typeof found === "object" ? found : null;
  const problem = diff ? diffProblem(diff) : "";
  const request = async () => {
    if (!diff || !askMerge || problem || busy) return;
    setBusy(true);
    setError("");
    const mine = generation.current;
    try {
      await requestReviewedMerge(diff, read, () => {
        if (generation.current !== mine) throw new Error("This review closed.");
        return askMerge();
      });
      if (generation.current === mine) onRequested();
    } catch (why) {
      setError(sentence(why));
    } finally {
      setBusy(false);
    }
  };
  const body = typeof found === "string" ? <p className="kit-note" role="status">{found}</p>
    : diff && (raw ? <pre className="evolve-diff-raw" tabIndex={0}>{diff.patch}</pre> : <SideBySide {...diff} />);
  return (
    <>
      <div className="kit-row">
        <button type="button" className="btn" aria-expanded={!review && found !== null} onClick={() => look(false)}>{found === null || review ? "See the changes" : "Hide the changes"}</button>
        <button type="button" className="btn" aria-haspopup="dialog" onClick={() => look(true)}>Review diff</button>
      </div>
      {review ? <Dialog size="full" title="Review diff" note={title} onClose={close}
        footer={<>
          <button type="button" className="btn" disabled={busy} onClick={close}>Back</button>
          {askMerge && <button type="button" className="btn primary" disabled={busy || !diff || !!problem} onClick={() => void request()}>
            {busy ? "Checking…" : "Ask to merge it"}
          </button>}
        </>}>
        <div className="kit-row">
          <code>Commit {commit}</code>
          {diff && <button type="button" className="btn" onClick={() => setRaw(!raw)}>{raw ? "Side by side" : "Unified diff"}</button>}
        </div>
        {askMerge && <p className="kit-note">The merge needs a separate approval in chat with the exact commits.</p>}
        {problem && <p role="alert" className="kit-error">{problem}</p>}
        {error && <p role="alert" className="kit-error">{error}</p>}
        {body}
      </Dialog> : body}
    </>
  );
}
