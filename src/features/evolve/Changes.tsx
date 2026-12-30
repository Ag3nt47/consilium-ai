import { useState } from "react";
import { SideBySide } from "../../SideBySide";
import { sentence } from "../backend";

/** A button that shows what a branch changes, read when it is first asked for. */
export function Changes({ read }: { read: () => Promise<{ patch: string; cut: boolean }> }) {
  const [found, setFound] = useState<{ patch: string; cut: boolean } | string | null>(null);
  const look = () => {
    if (found !== null) { setFound(null); return; }
    setFound("Reading…");
    read().then(setFound, (error) => setFound(sentence(error)));
  };
  return (
    <>
      <div className="kit-row"><button type="button" className="btn" aria-expanded={found !== null} onClick={look}>{found === null ? "See the changes" : "Hide the changes"}</button></div>
      {typeof found === "string" ? <p className="kit-note" role="status">{found}</p> : found && <SideBySide patch={found.patch} cut={found.cut} />}
    </>
  );
}
