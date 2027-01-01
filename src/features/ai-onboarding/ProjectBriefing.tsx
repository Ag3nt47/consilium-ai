import { useState } from "react";
import { sentence } from "../backend";
import { projectBriefing, type Profile, type ProjectPreview } from "./api";

type Action = "preview" | "approve" | "revoke";

export function ProjectBriefing({ profile, name, conversation, enabled, refresh }: {
  profile: Profile; name: string; conversation: string | null; enabled: boolean; refresh: () => Promise<void>;
}) {
  const [preview, setPreview] = useState<ProjectPreview | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const available = enabled && !!conversation && profile.briefing && !profile.stopped && profile.holds >= 3000;
  if (!available && !profile.project_mark) return null;

  async function run(action: Action) {
    setPending(true);
    setError("");
    try {
      const answer = await projectBriefing({
        agent: profile.agent, at: profile.at, conversation: conversation ?? "", action, expected: preview?.mark,
      });
      setPreview(answer);
      if (action !== "preview") await refresh();
    } catch (reason) {
      setPreview(null);
      setError(sentence(reason));
    } finally {
      setPending(false);
    }
  }

  return <div>
    {profile.project_mark && <p className="kit-note" role="status">You approved a project goal for this model. The priority applies only to its first three replies in the approved chat and folder while the goal is unchanged.</p>}
    {preview && available && <>
      <p className="kit-note">For {name} in {preview.folder}, move this existing project goal to the start of project memory for its first three replies in this chat? This replaces any previous choice for this model.</p>
      <blockquote>{preview.goal}</blockquote>
    </>}
    <div className="kit-row">
      {available && (preview ? <>
        <button type="button" className="btn primary" disabled={pending} onClick={() => void run("approve")}>Use goal in this chat</button>
        <button type="button" className="btn ghost" disabled={pending} onClick={() => setPreview(null)}>Cancel</button>
      </> : <button type="button" className="btn" disabled={pending} onClick={() => void run("preview")}>Preview project goal</button>)}
      {profile.project_mark && <button type="button" className="btn ghost" disabled={pending} onClick={() => void run("revoke")}>Revoke project goal</button>}
    </div>
    {error && <p className="kit-error" role="alert">{error}</p>}
  </div>;
}
