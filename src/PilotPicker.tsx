import { ACCESS_LEVELS, type AgentInfo } from "./api";
import type { Harness } from "./council-harnesses";

export interface PilotMenu {
  agents: AgentInfo[];
  saved: Harness[];
  assign: (harness: Harness, agent: string) => void;
  error: string;
}

/** A missing or stopped pilot never silently selects the first available AI. */
export function PilotPicker({ agents, name, value, choose, disabled }: {
  agents: AgentInfo[];
  name?: string;
  value: string;
  choose: (agent: string) => void;
  disabled?: boolean;
}) {
  const unavailable = value && !agents.some((agent) => agent.id === value);
  return <label className="pilot-picker">Choose Pilot AI
    <select aria-label={name ? `Choose Pilot AI for ${name}` : "Choose Pilot AI"}
      disabled={disabled || (!agents.length && !value)} value={value} onChange={(e) => choose(e.target.value)}>
      <option value="">{agents.length || value ? "No pilot assigned" : "No AIs available"}</option>
      {unavailable && <option value={value} disabled>{value} · Unavailable in this chat</option>}
      {[false, true].map((local) => {
        const group = agents.filter((a) => !!a.local_model === local);
        return group.length > 0 && <optgroup key={String(local)} label={local ? "Local AIs" : "Cloud AIs"}>
          {group.map((a) => <option key={a.id} value={a.id}>
            {a.name} · {ACCESS_LEVELS.find((level) => level.id === a.access)?.name}
          </option>)}
        </optgroup>;
      })}
    </select>
  </label>;
}

/** A pilot chosen directly in a catalogue also adds the row to the Council. */
export function CatalogPilot({ menu, harness }: { menu: PilotMenu; harness: Harness }) {
  const saved = menu.saved.find((h) => h.id === harness.id);
  return <div className="catalog-pilot">
    <PilotPicker agents={menu.agents} value={saved?.agent ?? ""} name={harness.name}
      choose={(agent) => menu.assign(harness, agent)} />
    {saved ? <small role="status">In Council</small> :
      <button type="button" className="link" onClick={() => menu.assign(harness, "")}>Add to Council</button>}
  </div>;
}
