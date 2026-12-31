import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { SideBySide } from "../../SideBySide";
import { validRepository } from "../../update-repository.mjs";
import { sentence } from "../backend";
import { ApprovalRow, Badge, Section, Switch, type Tone } from "../kit";
import { checkUpdates, decideUpdate, enableUpdates, linkSource, readUpdates, type Item, type View } from "./api";
import { decision, skillPatch } from "./review.mjs";

type Panel = "review" | "restore" | "unlink" | "link" | null;
interface Controls {
  run: (work: () => Promise<View>) => Promise<void>;
  panel: Panel;
  setPanel: (panel: Panel) => void;
}
const states: Record<Item["state"], [string, Tone]> = {
  unlinked: ["No source", "off"], current: ["Up to date", "good"], waiting: ["Waiting", "info"],
  review: ["Needs review", "warn"], skipped: ["Skipped", "off"], updated: ["Updated", "good"],
  error: ["Check failed", "bad"], pending: ["Pending", "busy"],
};
const groups: [Item["kind"], string, string][] = [
  ["tool", "Installed tools", "Review each installer before it runs. Your system may ask for administrator approval."],
  ["skill", "Skills", "Compare instructions before activating a change. You can restore the previous version."],
  ["module", "Modules", "Only verified modules signed by the existing trusted publisher can update here. Review permission changes in Modules."],
  ["project", "Projects", "Inspected repositories are read-only. Managed downloads stay in Consilium’s data folder and never change your working tree."],
];

type SourceProps = { id: string; skill: boolean } & Controls;

function Source(props: SourceProps) {
  const { id, panel, setPanel } = props;
  if (panel === "link") return <SourceForm {...props} />;
  return <div><button type="button" className="btn" onClick={() => setPanel("link")}>
    {id === "project" ? "Add managed download" : "Link GitHub source"}
  </button></div>;
}

function SourceForm({ id, skill, run, setPanel }: SourceProps) {
  const [repo, setRepo] = useState("");
  const [path, setPath] = useState("");
  const valid = validRepository(repo.trim());
  return (
    <form className="gh-source" onSubmit={(event) => {
      event.preventDefault();
      if (!valid || !path.trim()) return;
      void run(() => linkSource({ id, repo: repo.trim(), path: path.trim() }));
    }}>
      <label>GitHub repository<input required autoFocus spellCheck={false} placeholder="owner/repository" value={repo}
        onChange={(event) => setRepo(event.target.value)} /></label>
      <label>{skill ? "File on the default branch" : "Release asset name"}
        <input required spellCheck={false} placeholder={skill ? "skills/example/SKILL.md" : "package-{version}.zip"}
          value={path} onChange={(event) => setPath(event.target.value)} /></label>
      <button type="submit" className="btn" disabled={!valid || !path.trim()}>Save source</button>
      <button type="button" className="btn ghost" onClick={() => setPanel(null)}>Cancel</button>
      {repo && !valid && <p className="kit-error">Enter the owner and repository as owner/repository.</p>}
      {!skill && <p className="kit-note">Use <code>{"{version}"}</code> where the version changes in the file name.</p>}
    </form>
  );
}

function Update({ item, run, panel, setPanel }: { item: Item } & Controls) {
  const { id, name, kind, repo, path, installed, latest, state, message, previous } = item;
  const [label, tone] = states[state];
  const approve = decision(item, "approve"), skip = decision(item, "skip"), restore = decision(item, "restore");
  const patch = useMemo(() => panel === "review" && kind === "skill" ? skillPatch(item.before, item.after) : "",
    [panel, kind, item.before, item.after]);
  const source = [repo, path].filter(Boolean).join(" / ");
  const cancel = () => setPanel(null);
  const canLink = kind === "skill" || kind === "module" || (kind === "project" && !!path);
  return (
    <article className="gh-update" aria-label={name}>
      <div className="kit-row"><strong>{name}</strong><Badge tone={tone} mark>{label}</Badge></div>
      {source && <code>{source}</code>}
      {(installed || latest) && <div className="kit-row">
        {installed && <span>{kind === "project" ? "Local" : "Installed"} {installed}</span>}
        {latest && <span>Upstream {latest}</span>}
      </div>}
      {message && <p className={state === "error" ? "kit-error" : "kit-note"}>{message}</p>}
      {kind === "project" && item.location && <p className="kit-note">Saved location <code>{item.location}</code></p>}
      {item.wait_until > 0 && <p className="kit-note">
        {item.wait_version} is eligible after {new Date(item.wait_until * 1000).toLocaleString()}.
        {item.replaced && " The release file changed, so the 72-hour wait restarted."}
      </p>}
      {canLink && !repo && state === "unlinked" && <Source id={id} skill={kind === "skill"} run={run} panel={panel} setPanel={setPanel} />}
      {!panel && (approve || restore || (canLink && repo)) && (
        <div className="kit-row">
          {approve && <button type="button" className="btn" onClick={() => setPanel("review")}>Review update</button>}
          {restore && <button type="button" className="btn ghost" onClick={() => setPanel("restore")}>Restore version {previous}</button>}
          {canLink && repo && <button type="button" className="btn ghost" onClick={() => setPanel("unlink")}>Unlink</button>}
        </div>
      )}
      {panel === "review" && approve && skip && <>
        {patch && <SideBySide patch={patch} cut={false} />}
        <ApprovalRow title={item.reveal_only ? `Show the ${name} ${latest} download?` : `Update ${name} to ${latest}?`} exact={source} risk={kind === "tool" ? "high" : "normal"}
          why={item.reveal_only ? "This opens the folder. You can inspect the download before installing it."
            : kind === "tool" ? "This starts the installer once. Check the publisher before granting administrator access."
            : kind === "skill" ? "These instructions will be available to your AIs. Only approve text you trust."
              : "Only approve this release if you trust its source. This approval applies once."}
          approve={item.reveal_only ? "Show download" : kind === "tool" ? "Run installer once" : "Approve once"} deny="Skip this update"
          onOnce={() => run(() => decideUpdate(approve))} onDeny={() => run(() => decideUpdate(skip))} />
        <div><button type="button" className="btn ghost" onClick={cancel}>Decide later</button></div>
      </>}
      {panel === "restore" && restore && <ApprovalRow title={`Restore ${name} to version ${previous}?`}
        why="This replaces the active instructions with the saved version." approve="Restore" deny="Cancel"
        onOnce={() => run(() => decideUpdate(restore))} onDeny={cancel} />}
      {panel === "unlink" && <ApprovalRow title={`Stop checking ${name}?`} exact={source} approve="Unlink" deny="Cancel"
        onOnce={() => run(() => linkSource({ id, repo: "", path: "" }))} onDeny={cancel} />}
    </article>
  );
}

export function GitHubUpdates() {
  const [view, setView] = useState<View | null>(null);
  const [active, setActive] = useState<{ id: string; panel: Panel } | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const working = useRef(false);
  const failure = useRef<HTMLParagraphElement>(null);
  // A poll must never overtake an action and bring an old approval back.
  const run: Controls["run"] = useCallback(async (work) => {
    if (working.current) return;
    working.current = true;
    setBusy(true);
    try {
      setView(await work());
      setActive(null);
      setError("");
    } catch (reason) {
      setError(sentence(reason));
    } finally {
      working.current = false;
      setBusy(false);
    }
  }, []);
  useEffect(() => { void run(readUpdates); }, [run]);
  useEffect(() => { if (error) failure.current?.scrollIntoView({ block: "nearest" }); }, [error]);
  useEffect(() => {
    if (!view?.checking || busy || error) return;
    const timer = window.setTimeout(() => void run(readUpdates), 2000);
    return () => window.clearTimeout(timer);
  }, [view, busy, error, run]);

  const controls = (id: string): Controls => ({
    run, panel: active?.id === id ? active.panel : null,
    setPanel: (panel) => setActive(panel ? { id, panel } : null),
  });
  return (
    <>
      {error && <div className="kit-row">
        <p className="kit-error" ref={failure} role="alert">{error}</p>
        <button type="button" className="btn" disabled={busy} onClick={() => void run(readUpdates)}>Reload status</button>
      </div>}
      {!view && !error && <p role="status">Reading installed items…</p>}
      {view && <fieldset className="gh-updates kit" disabled={busy || view.checking || !!error} aria-label="GitHub updates">
        <Switch on={view.enabled} onChange={(enabled) => void run(() => enableUpdates({ enabled }))}
          label="Check GitHub at startup and every six hours"
          note="Releases verified only by checksum wait 72 hours. You can check manually at any time." />
        <div className="kit-row">
          <button type="button" className="btn" onClick={() => void run(checkUpdates)}>Check now</button>
          <span className="kit-note" role="status">{view.checking ? "Checking GitHub…" : busy ? "Working…"
            : view.checked ? `Last checked ${new Date(view.checked * 1000).toLocaleString()}` : "No check yet"}</span>
        </div>
        {groups.map(([kind, title, note]) => {
          const items = view.items.filter((item) => item.kind === kind);
          return <Section key={kind} title={title} note={note}>
            {!items.length && <p className="kit-note">No {title.toLowerCase()} found.</p>}
            {items.map((item) => <Update key={item.id} item={item} {...controls(item.id)} />)}
            {kind === "project" && <Source id="project" skill={false} {...controls("project")} />}
          </Section>;
        })}
      </fieldset>}
    </>
  );
}
