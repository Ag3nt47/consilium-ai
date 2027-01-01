import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useState } from "react";
import rawSkills from "../docs/offline-skills.json?raw";
import publicSkills from "../docs/local-skills/index.json";
import { IN_SHELL } from "./demo-guard.mjs";
import SourceOutline from "./SourceOutline";
import SourceDiagnostics from "./SourceDiagnostics";

interface Skill {
  summary: string;
  command: string;
  guidance: string;
}

const skills: Record<string, Skill> = JSON.parse(rawSkills);

function PublicSkills() {
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const words = query.toLowerCase().trim().split(/\s+/);
  const matches = publicSkills.filter(({ id, title, summary, keywords }) => {
    const search = [id, title, summary, ...keywords].join(" ").toLowerCase();
    return words.every((word) => search.includes(word));
  });

  function browse(file?: string) {
    const repo = "https://github.com/Ag3nt47/consilium-ai";
    const url = file ? `${repo}/blob/main/docs/local-skills/${file}` : `${repo}/tree/main/docs/local-skills`;
    setError("");
    if (IN_SHELL) void openUrl(url).catch((failure) => setError(String(failure)));
    else window.open(url, "_blank", "noopener,noreferrer");
  }

  return (
    <details>
      <summary>Public skill index · {publicSkills.length} runbooks</summary>
      <p className="muted">Search the starter runbooks included in this build. Personal runbooks and vault entries stay private.</p>
      <div className="row wrap gap-sm">
        <input type="search" placeholder="Task or keyword" aria-label="Search public skills"
          value={query} onChange={(event) => setQuery(event.target.value)} />
        <button type="button" className="link" onClick={() => browse()}>Open index on GitHub</button>
      </div>
      {error && <p role="alert">{error}</p>}
      {!matches.length && <p role="status">No matching runbooks.</p>}
      {matches.map((skill) => (
        <details key={skill.id}>
          <summary>{skill.title}</summary>
          <p>{skill.summary}</p>
          <p className="muted">{skill.file} · {skill.licence} · SHA-256 <code style={{ overflowWrap: "anywhere" }}>{skill.sha256}</code></p>
          <button type="button" className="link" onClick={() => browse(skill.file)}>Read latest version on GitHub</button>
        </details>
      ))}
    </details>
  );
}

function Runbook({ id }: { id: string }) {
  const [content, setContent] = useState<string>();
  const [error, setError] = useState<string>();

  async function load() {
    setContent(undefined);
    setError(undefined);
    try {
      setContent(await invoke<string>("read_runbook", { id }));
    } catch (failure) {
      setError(String(failure));
    }
  }

  return (
    <details>
      <summary onClick={(event) => { if (!event.currentTarget.closest("details")?.open) void load(); }}>{id}</summary>
      {error ? <p role="alert">{error}</p> : <pre style={{ whiteSpace: "pre-wrap" }}>{content ?? "Loading…"}</pre>}
    </details>
  );
}

export default function OfflineSkills({ copyText }: { copyText: (text: string) => Promise<void> }) {
  const [ids, setIds] = useState<string[]>();
  const [error, setError] = useState<string>();
  const [selected, setSelected] = useState<string[]>([]);
  const [copyStatus, setCopyStatus] = useState<"copying" | "copied" | "failed">();

  async function refresh() {
    setIds(undefined);
    setError(undefined);
    try {
      setIds(await invoke<string[]>("list_runbooks"));
    } catch (failure) {
      setError(String(failure));
    }
  }

  function select(id: string, checked: boolean) {
    setSelected((previous) => checked ? [...previous, id] : previous.filter((entry) => entry !== id));
    setCopyStatus(undefined);
  }

  async function copySelected() {
    setCopyStatus("copying");
    // Match offline-skills.mjs --export, including selection order and the final newline.
    const handoff = selected.map((id) => {
      const { summary, command, guidance } = skills[id];
      return [`## ${id}`, summary, command, guidance, ""].join("\n");
    }).join("\n");
    try {
      await copyText(handoff);
      setCopyStatus("copied");
    } catch {
      setCopyStatus("failed");
    }
  }

  return (
    <details className="small">
      <summary>Offline skills</summary>
      <PublicSkills />
      <p className="muted small">Open a skill to see its instructions. Run the examples from a Consilium source checkout.</p>
      <SourceOutline copyText={copyText} />
      <SourceDiagnostics copyText={copyText} />
      {Object.entries(skills).map(([id, skill]) => (
        <div className="offline-skill-row" key={id}>
          <input type="checkbox" aria-label={`Include ${id} in handoff`}
            checked={selected.includes(id)} disabled={copyStatus === "copying"}
            onChange={(event) => select(id, event.target.checked)} />
          <details>
            <summary>{skill.summary}</summary>
            <p>{skill.guidance}</p>
            <pre><code>{skill.command}</code></pre>
          </details>
        </div>
      ))}
      <button type="button" className="btn" disabled={!selected.length || copyStatus === "copying"}
        onClick={() => void copySelected()}>Copy selected skills</button>
      {copyStatus === "copied" && <p role="status">Skill handoff copied.</p>}
      {copyStatus === "failed" && <p role="alert">Could not copy the skill handoff. Try again.</p>}
      <details>
        <summary onClick={(event) => { if (!event.currentTarget.closest("details")?.open) void refresh(); }}>Local runbooks</summary>
        <p className="muted small">Save Markdown files in ~/.consilium/skills. Open a runbook to read it.</p>
        {error && <p role="alert">{error}</p>}
        {!error && !ids && <p role="status">Loading runbooks…</p>}
        {ids?.length === 0 && <p>No local runbooks found.</p>}
        {ids?.map((id) => <Runbook key={id} id={id} />)}
        <button type="button" onClick={() => void refresh()}>Refresh runbooks</button>
      </details>
    </details>
  );
}
