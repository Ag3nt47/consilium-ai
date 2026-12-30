import { useState } from "react";
import { api, IN_APP } from "../../api";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section } from "../kit";
import type { PanelProps } from "../registry";
import { choose, demoRestart, measure, view, type Model, type Speed, type Way } from "./api";
import { compared, hits, pending, WAYS } from "./speculation.mjs";

const gigabytes = (bytes: number) => `${(bytes / 1_000_000_000).toFixed(1)} GB`;

export function Panel({ onClose }: PanelProps) {
  const { on } = useCapability("speculation");
  const { data, error, refresh } = useEngine(() => view({}), "speculation/changed", [on]);
  const able = (data ?? []).filter((model) => !model.why_not), others = (data ?? []).filter((model) => model.why_not);
  return (
    <Dialog title="Guess ahead" size="wide" onClose={onClose} note="The server guesses the next words and the model checks them together. A wrong guess is thrown away, so only the speed changes.">
      {!on && <CapabilitySwitch id="speculation" />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {on && data && <>
        {!able.length && <EmptyState title="No local model here can use this yet.">It needs a model whose launcher on this computer starts llama.cpp's llama-server. A launcher is a small script in ~/.local/bin whose name ends in -server.</EmptyState>}
        {able.map((model) => <Settings key={model.id} model={model} refresh={refresh} />)}
        {others.length > 0 && <Section title="Other local models"><dl className="guess-others">{others.map((model) => <div key={model.id}><dt>{model.name}</dt><dd>{model.why_not}</dd></div>)}</dl></Section>}
      </>}
    </Dialog>
  );
}

function Settings({ model, refresh }: { model: Model; refresh: () => Promise<void> }) {
  const [busy, setBusy] = useState(""), [error, setError] = useState("");
  const { choice } = model, fits = model.drafts.filter((draft) => !draft.misfit), rest = model.drafts.filter((draft) => draft.misfit);
  const act = async (what: string, work: () => Promise<unknown>) => { setBusy(what); setError(""); try { await work(); await refresh(); } catch (reason) { setError(sentence(reason)); } finally { setBusy(""); } };
  const set = (way: Way, draft = choice.draft || fits[0]?.path || "", ahead = choice.ahead) => void act("set", () => choose({ id: model.id, way, draft, ahead }));
  const restart = () => void act("restart", async () => {
    if (!IN_APP) { demoRestart(); return; }
    await api.localPowerOff(model.id);
    const done = await api.localPowerOn(model.id, false);
    if (done.state !== "on" && done.state !== "starting") throw new Error(done.detail || "The model did not start again.");
  });
  const ways: [Way, boolean, string][] = [
    ["off", true, "Every word is worked out in turn."],
    ["text", model.text, model.text ? "Looks for the same words earlier in the conversation. Good for editing code and quoting. Takes no extra memory." : "This version of llama-server cannot do it."],
    ["model", model.second && fits.length > 0, !model.second ? "This version of llama-server cannot do it." : fits.length ? "Good for any text, and takes memory of its own." : "No smaller model with the same words was found near this one. The makers of a model often have a small one of the same family."],
  ];
  const wait = pending(model);
  const rows = (Object.entries(model.speeds) as [Way, Speed][]).map(([way, speed]) => ({ way, speed }));
  return (
    <Section title={model.name} note={model.model} actions={<Badge tone={model.on ? "good" : "off"} mark>{model.on ? "Running" : "Off"}</Badge>}>
      <fieldset className="guess-ways" disabled={!!busy}><legend className="visually-hidden">How {model.name} guesses</legend>
        {ways.map(([way, there, says]) => (
          <label key={way} data-off={!there || undefined}><input type="radio" name={`guess-${model.id}`} checked={choice.way === way} disabled={!there} onChange={() => set(way)} /><span><strong>{WAYS[way]}</strong><span className="kit-note">{says}</span></span></label>
        ))}
      </fieldset>
      {choice.way === "model" && (
        <div className="guess-model">
          <label><span>Second model</span><select value={choice.draft} disabled={!!busy} onChange={(event) => set("model", event.target.value)}>
            {!fits.some((draft) => draft.path === choice.draft) && <option value={choice.draft}>{choice.draft.split(/[\\/]/).pop()} (not there)</option>}
            {fits.map((draft) => <option key={draft.path} value={draft.path}>{draft.name}, {gigabytes(draft.bytes)}</option>)}</select></label>
          <label><span>Words ahead</span><select value={choice.ahead} disabled={!!busy} onChange={(event) => set("model", choice.draft, Number(event.target.value))}>{[...new Set([2, 4, 8, 16, 32, choice.ahead])].sort((a, b) => a - b).map((ahead) => <option key={ahead}>{ahead}</option>)}</select></label>
        </div>
      )}
      {rest.length > 0 && <details className="guess-rest"><summary>{rest.length} smaller {rest.length === 1 ? "model does" : "models do"} not fit</summary><ul>{rest.map((draft) => <li key={draft.path}><strong>{draft.name}</strong> {draft.misfit}</li>)}</ul></details>}
      {wait && <p className="guess-wait"><Badge tone="warn" mark>Not in use yet</Badge> {wait}</p>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      <div className="kit-row" role="status">
        {wait && model.on && <button type="button" className="btn primary" disabled={!!busy} onClick={restart}>{busy === "restart" ? "Starting again…" : "Turn it off and on"}</button>}
        <button type="button" className={wait && model.on ? "btn ghost" : "btn primary"} disabled={!!busy || !model.on || !model.running} onClick={() => void act("measure", () => measure({ id: model.id }))}>{busy === "measure" ? "Measuring, up to a few minutes…" : "Measure it as it runs now"}</button>
        {!model.on && <span className="kit-note">Turn the model on to measure it.</span>}
      </div>
      {rows.length > 0 && <DataTable caption={`Measured speeds of ${model.name}`} rows={rows} rowKey={(row) => row.way} columns={[
        { id: "way", label: "How", render: (row) => WAYS[row.way] },
        { id: "fresh", label: "New text, tokens/s", figure: true, sort: (row) => row.speed.fresh, render: (row) => row.speed.fresh.toFixed(1) },
        { id: "repeated", label: "Repeated text, tokens/s", figure: true, sort: (row) => row.speed.repeated, render: (row) => row.speed.repeated.toFixed(1) },
        { id: "against", label: "Against no guessing", render: (row) => { const said = compared(model.speeds, row.way); return row.way === "off" ? "" : <>{said ? <Badge tone={said.tone}>{said.text}</Badge> : "Measure without guessing too, to compare."} <span className="kit-note">{hits(row.speed)}</span></>; } },
      ]} />}
      <p className="kit-note">{model.server}{model.remote ? ". This server can also share one model's memory with other computers (its RPC option)." : ""}</p>
    </Section>
  );
}
