import { DocumentSearch } from "./DocumentSearch";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { api } from "../../api";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Switch, Tabs } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import {
  addVault, compareFolder, computers, foldersThere, forget, prepare, readAround, removeVault, search, searchLinked, showFile, sources, tick,
  type Answer, type Compared, type Hit, type Merged, type Place, type Source, type Sources, type Together,
} from "./api";
import { citation, comparison, comparisonCoverage, marked, method, quoted, searched } from "./library.mjs";

type View = "search" | "folders" | "copies" | "documents";
type Shown = Hit & { place?: Merged };

export const LibraryPanel = (props: PanelProps) => <Library {...props} vaults={false} />;
export const VaultPanel = (props: PanelProps) => <Library {...props} vaults />;

function Library({ ctx, onClose, vaults }: PanelProps & { vaults: boolean }) {
  const { on } = useCapability("library");
  const linked = useCapability("library_linked").on;
  const [view, setView] = useState<View>("search");
  const { data, error, refresh } = useEngine(() => sources({ conversation: ctx.conversation }), "library/*", [ctx.conversation, on]);
  const tabs = [{ id: "search", label: "Search" }, ...(!vaults ? [{ id: "documents", label: "Documents" }] : []), { id: "folders", label: "Folders" }, ...(linked ? [{ id: "copies", label: "Compare copies" }] : [])] as const;
  return (
    <Dialog title={vaults ? "Search an Obsidian vault" : "Search project files and notes"} size="wide" onClose={onClose}
      note="Every result includes its source. The files are only read, never changed.">
      {!on && <CapabilitySwitch id="library" />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {on && data && (
        <Tabs label="Parts of the search" tabs={tabs as readonly { id: View; label: string }[]} value={view} onChange={setView}>
          {view === "search" && <Search ctx={ctx} data={data} linked={linked} vaults={vaults} toFolders={() => setView("folders")} />}
          {view === "documents" && !vaults && <DocumentSearch ctx={ctx} key={ctx.conversation} />}
          {view === "folders" && <Folders ctx={ctx} data={data} linked={linked} refresh={refresh} />}
          {view === "copies" && linked && <>
            <Section title="Audit history" note="Choose Compare linked audit records in the audit log to check shared requests and decisions with a linked computer.">
              <button type="button" className="btn ghost" disabled={!ctx.conversation} onClick={() => {
                onClose();
                ctx.close("control-room");
                ctx.run("audit");
              }}>Open audit log</button>
            </Section>
            <Copies ctx={ctx} data={data} />
          </>}
        </Tabs>
      )}
    </Dialog>
  );
}

function SourceChoice({ data, value, onChange }: { data: Sources; value: string; onChange: (id: string) => void }) {
  return (
    <label className="library-source"><span>In</span>
      <select value={value} onChange={(event) => onChange(event.target.value)}>
        {data.sources.map((source) => <option key={source.id} value={source.id} disabled={!source.there}>{source.name}{source.kind === "vault" ? " (vault)" : source.kind === "shared" ? " (shared project)" : " (project)"}{source.there ? "" : ", not there"}</option>)}
      </select>
    </label>
  );
}

const first = (data: Sources, vaults: boolean) => (vaults ? data.sources.find((source) => source.kind === "vault" && source.there) : undefined) ?? data.sources.find((source) => source.there);

function PrepareFolder({ conversation, source }: { conversation: string | null; source: Source }) {
  const [pending, setPending] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const build = async () => {
    if (pending) return;
    setPending(true);
    setError("");
    setMessage("");
    try {
      const { files, passages, left_out } = await prepare({ conversation, source: source.id, expected: source.path });
      const skipped = left_out.large + left_out.private + left_out.beyond;
      setMessage(`Prepared ${files.toLocaleString()} files and ${passages.toLocaleString()} passages locally. ${skipped.toLocaleString()} skipped by size, privacy or scan limits.`);
    } catch (reason) { setError(sentence(reason)); }
    finally { setPending(false); }
  };
  return <div className="kit-row">
    <button type="button" className="btn ghost" disabled={pending} onClick={() => void build()}
      title="Build the local word index before asking a question. This leaves sharing and model settings unchanged.">
      {pending ? "Preparing local index…" : "Prepare local index"}
    </button>
    {error ? <small role="alert" className="kit-error">{error}</small> :
      <small role="status" className="kit-note">{message || "Ready the selected folder before your first question. Files stay here."}</small>}
  </div>;
}

function Search({ ctx, data, linked, vaults, toFolders }: { ctx: FeatureContext; data: Sources; linked: boolean; vaults: boolean; toFolders: () => void }) {
  const [chosen, setChosen] = useState("");
  const source = data.sources.find((one) => one.id === chosen && one.there) ?? first(data, vaults);
  const [words, setWords] = useState("");
  const [everywhere, setEverywhere] = useState(false);
  const [asked, setAsked] = useState("");
  const [state, setState] = useState<{ answer: Answer | null; together: Together | null; error: string; busy: boolean }>({ answer: null, together: null, error: "", busy: false });
  const [open, setOpen] = useState(0);
  const newest = useRef(0);
  const list = useRef<HTMLDivElement>(null);
  const id = source?.id ?? "", ask = linked && everywhere;

  // Another folder or another conversation: the old results say nothing about it.
  useEffect(() => { newest.current += 1; setState({ answer: null, together: null, error: "", busy: false }); setAsked(""); }, [id, source?.path, ask, ctx.conversation]);

  const run = async () => {
    const query = words.trim(), mine = ++newest.current;
    if (!query || !source) return;
    setState((now) => ({ ...now, busy: true, error: "" }));
    try {
      const args = { conversation: ctx.conversation, source: id, query };
      const next = ask ? { answer: null, together: await searchLinked(args) } : { answer: await search(args), together: null };
      if (mine !== newest.current) return;
      setState({ ...next, error: "", busy: false });
      setAsked(query);
      setOpen(0);
    } catch (reason) {
      if (mine === newest.current) setState({ answer: null, together: null, error: sentence(reason), busy: false });
    }
  };
  const hits: Shown[] = useMemo(() => state.answer?.hits ?? state.together?.hits.map((one) => ({ ...one, tags: [], linked_from: 0, place: one })) ?? [], [state]);
  const hit = hits[open];
  const arrows = (event: KeyboardEvent) => {
    const to = event.key === "ArrowDown" ? open + 1 : event.key === "ArrowUp" ? open - 1 : event.key === "Home" ? 0 : event.key === "End" ? hits.length - 1 : -1;
    if (to < 0 || to >= hits.length) return;
    event.preventDefault();
    setOpen(to);
    list.current?.querySelectorAll<HTMLElement>(".library-hit")[to]?.focus();
  };
  if (!source) {
    return <EmptyState title="There is no folder to search." action={<button type="button" className="btn primary" onClick={toFolders}>Add a vault</button>}>This conversation has no project. Choose one for it, or add an Obsidian vault or another folder of notes.</EmptyState>;
  }
  return (
    <div className="library">
      <form className="library-ask" role="search" onSubmit={(event) => { event.preventDefault(); void run(); }}>
        <input type="search" data-autofocus aria-label="What to look for" placeholder={source.kind === "vault" ? "Words, tag:project, path:journal, or \"exact words\"" : "What is it about? Words, path:docs, or \"exact words\""} value={words} onChange={(event) => setWords(event.target.value)} />
        <SourceChoice data={data} value={id} onChange={setChosen} />
        <button type="submit" className="btn primary" disabled={!words.trim() || state.busy}>{state.busy ? "Searching…" : "Search"}</button>
      </form>
      <PrepareFolder key={JSON.stringify([ctx.conversation, source.id, source.path])} conversation={ctx.conversation} source={source} />
      {linked && <Switch label="Ask linked computers too" on={everywhere} onChange={setEverywhere} />}
      <div className="library-said" role="status">
        {state.error ? <p className="kit-error">{state.error}</p>
          : state.together ? <Reports together={state.together} />
          : state.answer ? <><p>{searched(state.answer)}</p><p>{state.answer.problem ? `Found by the words in them only: ${state.answer.problem}` : method(state.answer.model)}</p></>
          : <p>{method(data.model)}</p>}
      </div>
      {asked && !hits.length && !state.busy && <EmptyState title="Nothing in this folder fits.">Try other words. {source.kind === "vault" ? "A tag is written tag:name." : "A file name works too."}</EmptyState>}
      {hits.length > 0 && (
        <div className="library-found">
          <div ref={list} className="library-hits" role="group" aria-label={`${hits.length} results`} onKeyDown={arrows}>
            {hits.map((one, at) => (
              <button key={`${one.place?.computer ?? ""}:${citation(one)}:${at}`} type="button" className="library-hit" aria-pressed={at === open} tabIndex={at === open ? 0 : -1} onClick={() => setOpen(at)}>
                <span className="library-path">{one.path}<span>:{one.start}{one.end > one.start && `-${one.end}`}</span></span>
                {one.heading && <span className="library-heading">{one.heading}</span>}
                <span className="library-snippet"><Marked text={one.text.length > 240 ? `${one.text.slice(0, 240)}…` : one.text} query={asked} /></span>
                <span className="library-marks">
                  {one.how !== "words" && <Badge tone="info">{one.how === "both" ? "Words and meaning" : "Similar in meaning"}</Badge>}
                  {one.place?.computer && <Badge tone="plain">On {one.place.computer}</Badge>}
                  {one.place && one.place.also.length > 0 && <Badge tone="good">Same in {one.place.also.length + 1} places</Badge>}
                  {one.place && one.place.older.length > 0 && <Badge tone="warn">Older version elsewhere</Badge>}
                  {one.tags.slice(0, 3).map((tag) => <Badge key={tag} tone="plain">#{tag}</Badge>)}
                </span>
              </button>
            ))}
          </div>
          {hit && <Reader key={`${hit.place?.computer ?? ""}:${citation(hit)}`} ctx={ctx} hit={hit} source={source} query={asked} />}
        </div>
      )}
    </div>
  );
}

function Marked({ text, query }: { text: string; query: string }) {
  return <>{marked(text, query).map((part, at) => (part.hit ? <mark key={at}>{part.text}</mark> : part.text))}</>;
}

function Reports({ together }: { together: Together }) {
  if (!together.computers.length) return <p>No computer is linked, so only this one was searched.</p>;
  return <p>{together.computers.map((one) => `${one.name}: ${one.problem ?? `${one.found} found`}`).join(" · ")}</p>;
}

const at = (place: Place) => `${place.computer || "This computer"}, ${place.folder}/${citation(place)}, changed ${dateAndTime(place.modified)}`;

/** The chosen passage with the lines around it, and what can be done with it. */
function Reader({ ctx, hit, source, query }: { ctx: FeatureContext; hit: Shown; source: Source; query: string }) {
  const away = hit.place?.computer ?? "";
  const [error, setError] = useState("");
  const { data, error: unread } = useEngine(() => (away ? Promise.resolve(null) : readAround({ conversation: ctx.conversation, source: source.id, path: hit.path, start: hit.start, end: hit.end })), undefined, [away, source.id, hit.path, hit.start, hit.end]);
  const from = data?.from ?? hit.start, lines = data?.lines ?? hit.text.split("\n");
  const open = (obsidian: boolean) => { setError(""); showFile({ conversation: ctx.conversation, source: source.id, path: hit.path, obsidian }).catch((reason) => setError(sentence(reason))); };
  const name = away ? `${hit.place?.folder} on ${away}` : source.kind === "vault" ? `my notes, ${source.name}` : "";
  return (
    <article className="library-reader" aria-label={`${hit.path}, lines ${hit.start} to ${hit.end}`}>
      <header><strong className="library-path">{hit.path}</strong><span className="kit-note">Lines {hit.start} to {hit.end}{data ? ` of ${data.of}` : ""}. Changed {dateAndTime(hit.modified)}.</span></header>
      <ol className="library-lines" start={from} tabIndex={0} aria-label="The passage and the lines around it">
        {lines.map((line, index) => {
          const number = from + index, inside = number >= hit.start && number <= hit.end;
          return <li key={number} value={number} data-inside={inside || undefined}><span aria-hidden="true">{number}</span><code>{inside ? <Marked text={line} query={query} /> : line}{"\n"}</code></li>;
        })}
      </ol>
      {data && data.linked_from.length > 0 && <p className="kit-note">Linked from {data.linked_from.join(", ")}.</p>}
      {hit.place && [...hit.place.also.map((place): [string, Place] => ["Same text", place]), ...hit.place.older.map((place): [string, Place] => ["Older version", place])].map(([kind, place]) => <p key={at(place)} className="kit-note">{kind}: {at(place)}.</p>)}
      {(error || unread) && <p className="kit-error" role="alert">{error || unread}</p>}
      <div className="kit-row">
        <button type="button" className="btn primary" onClick={() => { ctx.offerDraft(quoted(hit, name)); ctx.toast("The passage is in the message box, with its source."); }}>Put in the message</button>
        <button type="button" className="btn ghost" onClick={() => { navigator.clipboard.writeText(citation(hit)).then(() => ctx.toast("The source is copied."), () => setError("The source could not be copied.")); }}>Copy the source</button>
        {!away && source.kind === "vault" && <button type="button" className="btn ghost" onClick={() => open(true)}>Open in Obsidian</button>}
        {!away && <button type="button" className="btn ghost" onClick={() => open(false)}>Show the file</button>}
      </div>
    </article>
  );
}

function Folders({ ctx, data, linked, refresh }: { ctx: FeatureContext; data: Sources; linked: boolean; refresh: () => Promise<void> }) {
  const passages = useCapability("library_passages").on;
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState<{ title: string; exact?: string; why: string; approve: string; go: () => Promise<unknown> } | null>(null);
  const done = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try { await work(); await refresh(); } catch (reason) { setError(sentence(reason)); } finally { setBusy(false); }
  };
  const change = (source: Source, what: "for_ais" | "shared", on: boolean) => {
    const go = () => done(() => tick({ conversation: ctx.conversation, id: source.id, what, on }));
    if (!on) return void go();
    setAsking(what === "for_ais"
      ? { title: `Give the AIs passages of ${source.name}?`, exact: source.path, why: "Passages that fit a message go to every AI that answers it, cloud AIs included.", approve: "Allow", go }
      : { title: `Let linked computers search ${source.name}?`, exact: source.path, why: "Each of your linked computers may then ask for passages of it, whenever the switch is on.", approve: "Allow", go });
  };
  const pick = async () => { const path = await api.pickFolder(); if (path) await done(() => addVault({ path })); };
  const row = (source: Source): ReactNode => (
    <li key={source.id} className="library-folder">
      <div><strong>{source.name}</strong> <Badge tone={source.there ? "plain" : "bad"}>{source.there ? (source.kind === "vault" ? "Vault" : source.kind === "shared" ? "Project of another chat" : "Project of this chat") : "Not there"}</Badge><p className="kit-note library-path">{source.path}</p></div>
      <div className="library-ticks">
        {source.kind === "vault" && <Switch label="Passages for the AIs" on={source.for_ais} disabled={busy} onChange={(on) => change(source, "for_ais", on)} />}
        {(linked || source.shared) && <Switch label="Linked computers may search it" on={source.shared} disabled={busy} onChange={(on) => change(source, "shared", on)} />}
        {source.kind === "vault" && <button type="button" className="btn ghost" disabled={busy} onClick={() => void done(() => removeVault({ id: source.id }))}>Take off the list</button>}
      </div>
    </li>
  );
  return (
    <div className="library">
      {asking && <ApprovalRow title={asking.title} exact={asking.exact} why={asking.why} approve={asking.approve} deny="Leave it" onOnce={async () => { await asking.go(); setAsking(null); }} onDeny={() => setAsking(null)} />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      <Section title="Folders that can be searched" note="The project follows the open conversation. Vaults stay on the list until you take them off, and so does another project that linked computers may search."
        actions={<button type="button" className="btn ghost" disabled={busy} onClick={() => void pick()}>Add a folder of notes</button>}>
        {data.sources.length ? <ul className="library-folders">{data.sources.map(row)}</ul> : <EmptyState title="No folder yet.">Choose a project for this conversation, or add a vault.</EmptyState>}
        {data.found.length > 0 && <div><p className="kit-note">Obsidian also knows these on this computer:</p><div className="kit-row">
          {data.found.map((one) => <button key={one.path} type="button" className="btn ghost" title={one.path} disabled={busy} onClick={() => void done(() => addVault({ path: one.path }))}>Add {one.name}</button>)}</div></div>}
      </Section>
      <Section title="For the AIs">
        <CapabilitySwitch id="library_passages" />
        {passages && !data.sources.some((source) => source.kind === "vault" && source.for_ais) && <p className="kit-note">Only the project's files are used now, and only for AIs that may read the project. Tick a vault above to add its notes.</p>}
      </Section>
      <Section title="Linked computers"><CapabilitySwitch id="library_linked" /></Section>
      <Section title="By meaning" note={method(data.model)}
        actions={<button type="button" className="btn ghost" disabled={busy || !data.model.kept} onClick={() => setAsking({ title: "Delete what the model has learned of your files?", why: "The files stay as they are. While a model is chosen, it reads them again the next time you search.", approve: "Delete", go: () => done(() => forget()) })}>Delete what was kept</button>}>
        <div className="kit-row"><button type="button" className="btn ghost" onClick={() => ctx.openSettings("access")}>Choose a model in Settings</button></div>
      </Section>
    </div>
  );
}

/** Two copies of one folder, here and on a linked computer. */
function Copies({ ctx, data }: { ctx: FeatureContext; data: Sources }) {
  const peers = useEngine(() => computers(), "library/*");
  const there = (peers.data ?? []).filter((one) => one.connected);
  const [node, setNode] = useState(""), [folder, setFolder] = useState(""), [chosen, setChosen] = useState("");
  const source = data.sources.find((one) => one.id === chosen && one.there) ?? data.sources.find((one) => one.there), peer = there.find((one) => one.node_id === node) ?? there[0];
  const folders = useEngine(() => (peer ? foldersThere({ nodeId: peer.node_id }) : Promise.resolve([])), undefined, [peer?.node_id]);
  const picked = folders.data?.includes(folder) ? folder : folders.data?.find((name) => name === source?.name) ?? folders.data?.[0] ?? "";
  const [state, setState] = useState<{ of: string; found: Compared | null; error: string; busy: boolean }>({ of: "", found: null, error: "", busy: false });
  const of = JSON.stringify([ctx.conversation, source?.id, source?.path, peer?.node_id, picked]);
  const run = async () => {
    if (!source || !peer) return;
    setState({ of, found: null, error: "", busy: true });
    try { setState({ of, found: await compareFolder({ conversation: ctx.conversation, source: source.id, nodeId: peer.node_id, folder: picked }), error: "", busy: false }); } catch (reason) { setState({ of, found: null, error: sentence(reason), busy: false }); }
  };
  if (!peer) return <EmptyState title="No linked computer is connected.">Connect one first, and turn this switch on there as well.</EmptyState>;
  const now = state.of === of ? state : null;
  const names = (title: string, list: string[], all: number) => list.length > 0 && <Section title={title}><ul className="library-names">{list.map((path) => <li key={path}>{path}</li>)}</ul>{all > list.length && <p className="kit-note">And {all - list.length} more.</p>}</Section>;
  return (
    <div className="library">
      <p className="kit-note">The comparison treats runs of whitespace as a single space. Check indentation separately. Ignored files and files skipped by size or privacy rules are outside this check. Neither copy changes.</p>
      <div className="library-ask">
        <SourceChoice data={data} value={source?.id ?? ""} onChange={setChosen} />
        <label className="library-source"><span>With</span><select value={peer.node_id} onChange={(event) => setNode(event.target.value)}>{there.map((one) => <option key={one.node_id} value={one.node_id}>{one.name}</option>)}</select></label>
        <label className="library-source"><span>Folder there</span><select value={picked} disabled={!folders.data?.length} onChange={(event) => setFolder(event.target.value)}>{(folders.data ?? []).map((name) => <option key={name} value={name}>{name}</option>)}</select></label>
        <button type="button" className="btn primary" disabled={!source || !picked || state.busy} onClick={() => void run()}>{state.busy ? "Comparing…" : "Compare"}</button>
      </div>
      {folders.error && <p className="kit-error" role="alert">{peer.name}: {folders.error}</p>}
      {now?.error && <p className="kit-error" role="alert">{now.error}</p>}
      {now?.found && <><p role="status"><strong>{comparison(now.found)}</strong> {comparisonCoverage(now.found)}</p>
        {names("Different, later timestamp here", now.found.changed.filter((one) => one.newer_here === true).map((one) => one.path), 0)}
        {names(`Different, later timestamp on ${peer.name}`, now.found.changed.filter((one) => one.newer_here === false).map((one) => one.path), 0)}
        {names("Different, equal or missing timestamps", now.found.changed.filter((one) => one.newer_here == null).map((one) => one.path), 0)}
        {now.found.differ > now.found.changed.length && <p className="kit-note">{now.found.differ - now.found.changed.length} more files differ and are not listed.</p>}
        {names("Only here", now.found.here, now.found.only_here)}
        {names(`Only on ${peer.name}`, now.found.there, now.found.only_there)}
      </>}
    </div>
  );
}
