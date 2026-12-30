import { useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, type Column, type Tone } from "../kit";
import type { PanelProps } from "../registry";
import { meshView, saveMeshSettings, type Heat, type MeshComputer, type MeshMove, type Reading, type Why } from "./api";
import { poolFit } from "./pool.mjs";

const HEAT: Record<Heat, string> = { unknown: "Heat not known", normal: "Cool enough", warm: "Warm", hot: "Hot" };
const WHY: Record<Why, string> = { battery: "low battery", saver: "power saving is on", heat: "hot", busy: "already answering" };
const gib = (mb: number) => `${(mb / 1024).toFixed(1)} GB`;

function power({ supply, watts }: Reading) {
  if (supply.on_battery === null) return "Power source not known";
  if (!supply.on_battery) return supply.battery ? "Plugged in" : "On mains power";
  return `On battery${watts ? `, using ${watts} W` : ""}${supply.saver ? ", power saving on" : ""}`;
}

function Health({ reading }: { reading: Reading }) {
  const { supply, heat, celsius, cards } = reading;
  return <>
    <p>{power(reading)}. {HEAT[heat]}{celsius === null ? "" : `, warmest sensor ${celsius} °C`}.</p>
    {supply.battery && <Meter label="Battery" value={supply.percent} tone={supply.percent !== null && supply.percent <= 20 ? "bad" : supply.on_battery ? "warn" : "good"} />}
    {cards.map((card, index) => <Meter key={index} label={card.name} value={card.free_mb === null ? null : card.total_mb - card.free_mb} max={card.total_mb}
      text={card.free_mb === null ? `${gib(card.total_mb)}, free memory not known` : `${gib(card.free_mb)} of ${gib(card.total_mb)} free`} />)}
  </>;
}

function state({ connected, word, strain }: MeshComputer): [Tone, string] {
  if (!connected) return ["off", "Not connected"];
  if (!word) return ["plain", "Keeps to itself"];
  if (word.lends) return ["good", "Takes work"];
  return strain ? ["warn", `Takes no work: ${WHY[strain]}`] : ["plain", "Takes no work now"];
}

export function MeshPanel({ ctx, onClose }: PanelProps) {
  const { data, error, refresh } = useEngine(() => meshView(), "mesh/changed");
  const [level, setLevel] = useState<string | null>(null);
  const [failed, setFailed] = useState("");
  const [size, setSize] = useState("");
  const nameOf = (node: string) => data?.computers.find((one) => one.node === node)?.name ?? "A computer no longer linked";
  const columns: Column<MeshMove>[] = [
    { id: "at", label: "When", sort: (row) => row.at, render: (row) => dateAndTime(row.at) },
    { id: "agent", label: "AI", render: (row) => ctx.agents.find((agent) => agent.id === row.agent)?.name ?? row.agent },
    { id: "node", label: "Written on", render: (row) => nameOf(row.node) },
    { id: "why", label: "This computer was", render: (row) => WHY[row.why] },
    { id: "worked", label: "Outcome", render: (row) => (row.worked === null ? <Badge tone="busy" mark>Writing</Badge> : row.worked ? <Badge tone="good" mark>Answered there</Badge> : <Badge tone="warn" mark>Written here after all</Badge>) },
    { id: "took", label: "Took", figure: true, sort: (row) => row.took_ms, render: (row) => (row.took_ms === null ? "" : `${(row.took_ms / 1000).toFixed(1)} s`) },
  ];
  const pool = useMemo(() => data && poolFit([
    { id: "", name: data.name, cards: data.here.cards },
    ...data.computers.filter((one) => one.connected).map((one) => ({ id: one.node, name: one.name, cards: one.word?.reading?.cards ?? null })),
  ], Number(size) * 1024), [data, size]);
  async function save(battery_below: number) {
    setFailed("");
    try { await saveMeshSettings({ settings: { battery_below } }); setLevel(null); await refresh(); } catch (reason) { setFailed(sentence(reason)); }
  }
  const shown = level ?? String(data?.settings.battery_below ?? 50);
  return (
    <Dialog size="wide" title="Linked computers at work" note="How each computer is doing, and who writes a local AI's answer when this one is strained." onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => void refresh()}>Read again</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      {error && <p className="kit-error" role="alert">{error}</p>}
      <CapabilitySwitch id="device_power" />
      <CapabilitySwitch id="mesh_lend" />
      <CapabilitySwitch id="mesh_route" />
      <Section title="Computers">
        {!data ? <p className="kit-note">{error ? "" : "Reading the sensors…"}</p> : <ul className="mesh-computers">
          <li className="mesh-computer">
            <header><h4>{data.name} (this one)</h4><Badge tone={data.strain ? "warn" : "good"} mark>{data.strain ? `Strained: ${WHY[data.strain]}` : "Doing well"}</Badge></header>
            <Health reading={data.here} />
            {data.answering > 0 && <p className="kit-note">{data.answering === 1 ? "One local AI is" : `${data.answering} local AIs are`} answering here.</p>}
          </li>
          {data.computers.map((one) => {
            const [tone, text] = state(one);
            return (
              <li className="mesh-computer" key={one.node}>
                <header><h4>{one.name}</h4><Badge tone={tone} mark>{text}</Badge></header>
                {one.word?.reading ? <Health reading={one.word.reading} />
                  : one.connected && <p className="kit-note">It does not say how it is doing. Turn on “Tell linked computers how this one is doing” there. A version before this one cannot say it.</p>}
                {one.free_memory_mb !== null && one.total_memory_mb !== null && <Meter label="Memory" value={one.total_memory_mb - one.free_memory_mb} max={one.total_memory_mb} text={`${gib(one.free_memory_mb)} of ${gib(one.total_memory_mb)} free`} />}
                {one.connected && <p className="kit-note">{one.models.length ? `Same local AIs as here: ${one.models.join(", ")}` : "It has no local AI with the same model as here, so no answer can move there."}</p>}
              </li>
            );
          })}
        </ul>}
        {data && !data.computers.length && <EmptyState title="No linked computer yet." action={<button type="button" className="btn" onClick={() => ctx.openSettings("connections")}>Link a computer</button>}>Link one of your own computers, and it appears here.</EmptyState>}
      </Section>
      <Section title="When this computer counts as strained">
        <p className="kit-note">When it is hot, when power saving is on, or when it runs on battery at or below this level. What a computer cannot measure never counts as a reason.</p>
        <form className="mesh-field" onSubmit={(event) => { event.preventDefault(); void save(Number(shown)); }}>
          <label htmlFor="mesh-battery">Battery level in percent</label>
          <input id="mesh-battery" type="number" min={5} max={100} required value={shown} onChange={(event) => setLevel(event.target.value)} />
          <button type="submit" className="btn" disabled={level === null}>Save</button>
        </form>
        {failed && <p className="kit-error" role="alert">{failed}</p>}
      </Section>
      <Section title="Answers that were moved">
        <DataTable caption="Answers moved to a linked computer since Consilium started" columns={columns} rows={data?.moves ?? []} rowKey={(row) => `${row.at}${row.node}${row.agent}`}
          empty={<EmptyState title="None since Consilium started.">An answer moves only when both computers allow it, and comes back here if the other one fails.</EmptyState>} />
      </Section>
      <Section title="Graphics memory together">
        <p className="kit-note">Works out where a model's weights would fit. It starts nothing: Consilium runs each model whole on one computer. A model split over a network answers much more slowly than one that fits on one computer.</p>
        <div className="mesh-field">
          <label htmlFor="mesh-size">Size of the model's file in GB</label>
          <input id="mesh-size" type="number" min={0} step="0.1" value={size} onChange={(event) => setSize(event.target.value)} />
        </div>
        {pool && <div role="status">
          <p>{num(Math.round(pool.total / 1024))} GB can be used on the graphics cards that report their free memory.{" "}
            {pool.kind === "card" && "One card holds this model."}
            {pool.kind === "computer" && "The cards of one computer hold this model."}
            {pool.kind === "split" && "Only cards in several computers together hold it, with a runner that can split a model."}
            {pool.kind === "none" && `It does not fit: ${gib(pool.missing ?? 0)} are missing.`}</p>
          {pool.parts.length > 0 && <ul className="mesh-parts">{pool.parts.map((part) => <li key={`${part.computer}${part.index}`}>{gib(part.share)} on {part.card}, {part.computerName}</li>)}</ul>}
          {pool.unknown.length > 0 && <p className="kit-note">Not counted, because they do not say: {pool.unknown.join(", ")}.</p>}
        </div>}
      </Section>
    </Dialog>
  );
}
