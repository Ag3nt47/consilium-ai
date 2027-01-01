import { useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Graph, Section, Tabs, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { askCopy, forgetMap, listMaps, planParts, readCommand, readMap, runMap } from "./api";
import { effectTone, graphOf, leftOut, needs, usedPackages, type CommandMap, type MapPackage, type ProjectMap } from "./map.mjs";

type View = "map" | "parts" | "packages" | "command";
const TABS = [{ id: "map", label: "Map" }, { id: "parts", label: "Put together" }, { id: "packages", label: "Packages" }, { id: "command", label: "A command" }] as const;
const PACKAGES: Column<MapPackage & { parts: string[] }>[] = [
  { id: "name", label: "Package", sort: (row) => row.name, render: (row) => row.name },
  { id: "version", label: "Version asked for", render: (row) => row.version || "Any" },
  { id: "kind", label: "From", sort: (row) => row.kind, render: (row) => row.kind },
  { id: "parts", label: "Named in", sort: (row) => row.parts.length, render: (row) => (row.parts.length ? row.parts.join(", ") : row.dev ? "No code. A tool for building or testing." : "No code that was read") },
];

export function DeconstructPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("deconstruct");
  const [view, setView] = useState<View>("map");
  const [chosenMap, setChosenMap] = useState<string | null>(null);
  const [target, setTarget] = useState("");
  const [goal, setGoal] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const { data: maps, error, refresh } = useEngine(() => listMaps(), "deconstruct/changed", []);
  const id = chosenMap && maps?.some((map) => map.id === chosenMap) ? chosenMap : maps?.find((map) => map.conversation === ctx.conversation)?.id ?? maps?.[0]?.id ?? null;
  const { data: map, error: unread } = useEngine(async () => (id ? readMap({ id }) : null), undefined, [id]);
  const start = async () => {
    if (!ctx.conversation) return;
    setBusy(true);
    setSaid(null);
    try {
      const made = await runMap({ conversation: ctx.conversation, target, goal });
      if (made.id) { await refresh(); setChosenMap(made.id); setView("map"); }
      else setSaid({ wrong: false, text: `${made.asked} is not on this computer yet. A request to fetch it waits in the chat; the map is made as soon as you approve it there.` });
    } catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Deconstruct" note="A project taken apart into its parts and what they lean on. Reading runs nothing." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="deconstruct" />
      <Tabs label="What to look at" tabs={TABS} value={view} onChange={setView}>
        {view === "command" ? <CommandView /> : <>
          <form className="deconstruct-ask" onSubmit={(event) => { event.preventDefault(); void start(); }}>
            <label>Folder or repository<input value={target} onChange={(event) => setTarget(event.target.value)} placeholder="Empty for the whole project" spellCheck={false} /></label>
            <label>What for<input value={goal} onChange={(event) => setGoal(event.target.value)} placeholder="Optional, such as: a version for the terminal" maxLength={300} /></label>
            <button type="submit" className="btn" disabled={!on || busy || !ctx.conversation}>{busy ? "Reading…" : "Take apart"}</button>
          </form>
          {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
          {(error || unread) && <p className="kit-error" role="alert">The map could not be read: {error || unread}</p>}
          {!!maps?.length && <div className="deconstruct-which">
            <label>Map <select value={id ?? ""} onChange={(event) => setChosenMap(event.target.value)}>
              {maps.map((item) => <option key={item.id} value={item.id}>{item.name}, {dateAndTime(item.made_at)}</option>)}
            </select></label>
            {id && <button type="button" className="btn ghost" onClick={() => void forgetMap({ id }).then(refresh).catch((reason) => ctx.fail(sentence(reason)))}>Forget this map</button>}
          </div>}
          {maps && !maps.length && <EmptyState title="Nothing was taken apart yet.">{on ? "Press Take apart, or write /deconstruct in the chat." : "Turn it on above first."}</EmptyState>}
          {map && view === "map" && <MapView key={map.id} map={map} />}
          {map && view === "parts" && <PartsView key={map.id} map={map} ctx={ctx} on={on} onClose={onClose} />}
          {map && view === "packages" && <PackagesView map={map} />}
        </>}
      </Tabs>
    </Dialog>
  );
}

function MapView({ map }: { map: ProjectMap }) {
  const [everything, setEverything] = useState(false);
  const [chosen, setChosen] = useState<string | null>(null);
  const picture = useMemo(() => graphOf(map, everything ? undefined : new Set(["code", "interface", "scripts", "styles"])), [map, everything]);
  const shown = picture.nodes.length ? picture : graphOf(map);
  const part = map.parts.find((item) => item.id === chosen) ?? null, near = part && needs(map, part.id);
  const lines = map.files.reduce((sum, file) => sum + file.lines, 0);
  return <>
    <p className="deconstruct-facts">
      <strong>{map.name}</strong> {num(map.files.length)} files, {num(lines)} lines, {num(map.parts.length)} parts. Licence: {map.licence ?? "none found"}.{map.source.commit ? ` Commit ${map.source.commit}.` : ""}
    </p>
    {map.goal && <p className="kit-note">For: {map.goal}</p>}
    <Section title="How the parts lean on each other" note="An arrow goes from a part to one it uses. Choose a part to see the files behind the arrows."
      actions={<label className="deconstruct-check"><input type="checkbox" checked={everything} onChange={(event) => setEverything(event.target.checked)} /> Tests, documents and settings too</label>}>
      <Graph label={`Parts of ${map.name}`} nodes={shown.nodes} edges={shown.edges} selected={chosen} onSelect={(next) => setChosen((now) => (now === next ? null : next))} />
      {part && near && <div className="deconstruct-part" role="region" aria-label={part.id}>
        <h5>{part.id} <Badge>{part.role}</Badge> <Badge>{part.language}</Badge></h5>
        <p>{num(part.files.length)} {part.files.length === 1 ? "file" : "files"}, {num(part.lines)} lines.{part.entries.length > 0 && ` Starts at ${part.entries.join(", ")}.`}{part.packages.length > 0 && ` Packages: ${part.packages.join(", ")}.`}</p>
        <Links title="Uses" links={near.uses} side="to" />
        <Links title="Used by" links={near.usedBy} side="from" />
        <details><summary>Files</summary><ul className="deconstruct-files">{part.files.slice(0, 200).map((file) => <li key={file}>{file}</li>)}</ul>{part.files.length > 200 && <p className="kit-note">And {num(part.files.length - 200)} more.</p>}</details>
      </div>}
    </Section>
    {map.circles.length > 0 && <Section title="Circles" note="These parts lean on each other, so none of them can be built or moved alone.">
      <ul className="deconstruct-list">{map.circles.map((ring) => <li key={ring.join()}>{ring.join(", ")}</li>)}</ul>
    </Section>}
    {map.commands.length > 0 && <Section title="What the project says can be run" note="Read from its own files. Nothing was run.">
      <ul className="deconstruct-list">{map.commands.slice(0, 30).map((item) => <li key={item.from + item.name}><strong>{item.name}</strong> <code>{item.run}</code> <span className="kit-note">{item.from}</span></li>)}</ul>
    </Section>}
    {(leftOut(map).length > 0 || map.cautions.length > 0) && <Section title="What to know about this map">
      <ul className="deconstruct-list">{[...leftOut(map), ...map.cautions].map((line) => <li key={line}>{line}</li>)}</ul>
    </Section>}
  </>;
}

function Links({ title, links, side }: { title: string; links: ProjectMap["links"]; side: "from" | "to" }) {
  if (!links.length) return null;
  return <div><strong>{title}</strong><ul className="deconstruct-list">{links.map((link) => <li key={link[side]}>{link[side]} <span className="kit-note">{link.examples.join("; ")}{link.count > link.examples.length ? ` and ${num(link.count - link.examples.length)} more` : ""}</span></li>)}</ul></div>;
}

function PartsView({ map, ctx, on, onClose }: { map: ProjectMap; ctx: PanelProps["ctx"]; on: boolean; onClose: () => void }) {
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [goal, setGoal] = useState(map.goal);
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const [asking, setAsking] = useState(false);
  const [includeImages, setIncludeImages] = useState(false);
  const { data, error, loading, refresh } = useEngine(() => planParts({ id: map.id, parts: [...picked], goal: "", includeImages: on && includeImages }), undefined, [map.id, picked, on, includeImages]);
  const plan = data?.plan;
  const ask = async () => {
    if (!ctx.conversation || !on || !plan || loading || error) return;
    setAsking(true);
    setSaid(null);
    try {
      await askCopy({ conversation: ctx.conversation, id: map.id, parts: [...picked], goal, includeImages, previewDigest: plan.digest });
      setSaid({ wrong: false, text: "A request with the exact folder waits in the chat. The copy is made when you approve it there." });
    } catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); } finally { setAsking(false); }
  };
  return <>
    <Section title="Parts to take" note="None ticked takes all of them but tests and documents. Whatever the chosen parts lead to comes along by itself.">
      <div className="deconstruct-picks">{map.parts.map((part) => <label key={part.id} className="deconstruct-check">
        <input type="checkbox" disabled={asking} checked={picked.includes(part.id)} onChange={(event) => {
          setSaid(null);
          setPicked(event.target.checked ? [...picked, part.id] : picked.filter((item) => item !== part.id));
        }} /> {part.id}
      </label>)}</div>
      <label className="deconstruct-check">
        <input type="checkbox" disabled={!on || asking} checked={on && includeImages} onChange={(event) => { setSaid(null); setIncludeImages(event.target.checked); }} />
        Include referenced images
      </label>
      <p className="kit-note">Preview up to 128 local PNG, JPEG, GIF or WebP files. The limit is 2 MiB each and 8 MiB in total. Copies retain embedded metadata.</p>
      <button type="button" className="btn ghost" disabled={asking || loading} onClick={() => { setSaid(null); void refresh(); }}>Refresh preview</button>
      <label className="deconstruct-goal">What for<input value={goal} maxLength={300} onChange={(event) => setGoal(event.target.value)} /></label>
    </Section>
    {error && <p className="kit-error" role="alert">{error}</p>}
    {loading && <p role="status">Checking the files…</p>}
    {!loading && !error && plan && <Section title={`Build order: ${num(plan.files.length)} files, ${num(Math.ceil(plan.bytes / 1024))} KB`} note="Each part needs only parts above it, circles apart.">
      <ol className="deconstruct-stages">{plan.stages.map((stage) => <li key={stage.part}>
        <strong>{stage.part}</strong> {!stage.chosen && <Badge tone="info">Comes along</Badge>} <span className="kit-note">{num(stage.files.length)} of {num(stage.of)} files, {num(stage.lines)} lines{stage.uses.length ? `. Uses ${stage.uses.join(", ")}` : ""}</span>
      </li>)}</ol>
      {plan.packages.length > 0 && <p>Packages it needs: {plan.packages.map((item) => `${item.name} ${item.version}`.trim()).join(", ")}.</p>}
      {plan.unlisted.length > 0 && <p>Named in the code but on no list: {plan.unlisted.join(", ")}.</p>}
      {plan.changed.length > 0 && <p className="kit-error" role="alert">Changed since the map was made: {plan.changed.slice(0, 5).join(", ")}. Take the project apart again before a copy is made.</p>}
      {on && includeImages && <div className="deconstruct-images">
        <strong>Images in the copy ({Object.keys(plan.images ?? {}).length})</strong>
        <ul className="deconstruct-files">{Object.entries(plan.images ?? {}).map(([path, image]) =>
          <li key={path}>{path} · {num(Math.ceil(image.bytes / 1024))} KB</li>)}</ul>
      </div>}
      {plan.beside.length > 0 && <p className="deconstruct-caution">References outside this copy include {plan.beside.slice(0, 8).join("; ")}{plan.beside.length > 8 ? "; and more" : ""}.</p>}
      {plan.missing.length > 0 && <p className="kit-note">Already missing in the original: {plan.missing.slice(0, 5).join("; ")}.</p>}
      <div className="kit-row">
        <button type="button" className="btn" disabled={!on || asking || !ctx.conversation || plan.changed.length > 0} onClick={() => void ask()}>Copy them to a new folder…</button>
        <button type="button" className="btn ghost" onClick={() => { ctx.offerDraft(`${data.text}${goal ? `\nGoal: ${goal}\n` : ""}\nBuild this in that order. Show me the first part before you go on.`); onClose(); }}>Ask the council to rebuild it</button>
      </div>
      {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
    </Section>}
  </>;
}

function PackagesView({ map }: { map: ProjectMap }) {
  const rows = useMemo(() => usedPackages(map), [map]);
  return <Section title="Packages from outside" note="What the project's own lists ask for, and which parts name it.">
    <DataTable caption="Packages" columns={PACKAGES} rows={rows} rowKey={(row) => `${row.kind} ${row.name}`} firstSort={{ column: "name", direction: "ascending" }} empty="No list of dependencies was found." />
    {map.unlisted.length > 0 && <p>Named in the code but on no list: {map.unlisted.join(", ")}.</p>}
  </Section>;
}

function CommandView() {
  const [text, setText] = useState("");
  const [map, setMap] = useState<CommandMap | null>(null);
  const [error, setError] = useState("");
  const read = async () => {
    setError("");
    try { setMap(await readCommand({ text })); } catch (reason) { setMap(null); setError(sentence(reason)); }
  };
  return <Section title="What would this command do?" note="It is read here and never run. In the chat: /deconstruct and the command in backticks.">
    <form className="deconstruct-command" onSubmit={(event) => { event.preventDefault(); void read(); }}>
      <textarea aria-label="Command" value={text} rows={3} spellCheck={false} onChange={(event) => setText(event.target.value)} placeholder="tar -xzf old.tgz && make install" />
      <button type="submit" className="btn" disabled={!text.trim()}>Take apart</button>
    </form>
    {error && <p className="kit-error" role="alert">{error}</p>}
    {map && <div className="deconstruct-steps">
      <pre className="kit-exact" tabIndex={0}>{map.text}</pre>
      <p><Badge tone={effectTone(map.effect)}>{map.effect.replace("-", " ")}</Badge> {map.intent}</p>
      {map.cautions.map((line) => <p key={line} className="deconstruct-caution">{line}</p>)}
      <ol>{map.steps.map((step, at) => <li key={at}>{step.after && <em>{step.after}: </em>}<strong>{step.program || "the shell"}</strong> {step.does} <Badge tone={effectTone(step.effect)}>{step.effect.replace("-", " ")}</Badge>
        {step.on.length > 0 && <div className="kit-note">On {step.on.join(", ")}</div>}{step.notes.length > 0 && <div className="kit-note">{step.notes.join("; ")}</div>}</li>)}</ol>
    </div>}
  </Section>;
}
