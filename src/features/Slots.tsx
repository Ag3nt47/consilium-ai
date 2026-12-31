// The places in the window where features appear. Each is one line in App.tsx without a prop:
// what they need comes from the hub, and a place with nothing in it draws nothing.
import type { ComponentType } from "react";
import { FEATURES } from "./all";
import { useCapabilities } from "./capabilities";
import { FeatureGuard, attempt } from "./guard";
import { useFeatureContext, useOpenPanels } from "./hub";
import { CapabilitySwitch } from "./kit/CapabilitySwitch";
import { Section } from "./kit/Section";
import type { PanelProps, SettingsPane, SlotName } from "./registry";

export function FeatureSlot({ name }: { name: SlotName }) {
  const ctx = useFeatureContext();
  const entries = FEATURES.flatMap((feature) => feature.slots?.[name] ?? []).filter((entry) => attempt(`The button ${entry.id}`, () => entry.when?.(ctx) ?? true, false));
  if (!entries.length) return null;
  const className = name === "council-links" ? "link" : name.startsWith("topbar") ? "btn ghost compact-action"
    : name === "composer-actions" ? "btn small-btn" : name === "usage-actions" ? "btn ghost" : "btn wide feature-slot-button";
  return (
    <>
      {entries.map((entry) => {
        if (entry.render) return <FeatureGuard key={entry.id} what={`The part ${entry.id}`}><entry.render ctx={ctx} /></FeatureGuard>;
        const badge = attempt(`The count on ${entry.id}`, () => entry.badge?.(ctx), null), pressed = attempt(`The state of ${entry.id}`, () => entry.pressed?.(ctx), undefined);
        return (
          <button key={entry.id} type="button" className={pressed ? `${className} on` : className} title={entry.title}
            aria-pressed={pressed} onClick={() => entry.run?.(ctx)}>
            {entry.label}{badge && <span className="feature-slot-badge">{badge}</span>}
          </button>
        );
      })}
    </>
  );
}

const BROKEN = <p className="kit-error" role="alert">This part could not be shown. The rest of Settings works as usual.</p>;
const PANES: readonly string[] = ["appearance", "access", "council", "tools", "voice-packs", "model-packs", "connections", "application"];

/**
 * What the features add to one Settings pane: their own parts, then every switch the engine lists
 * for this pane that no feature draws itself. A switch whose pane Settings does not have stands in
 * the last one, so none is ever out of reach.
 */
export function FeatureSettings({ pane }: { pane: SettingsPane }) {
  const ctx = useFeatureContext();
  const { list } = useCapabilities();
  const own = FEATURES.flatMap((feature) => feature.settings ?? []).filter((entry) => entry.pane === pane)
    .sort((a, b) => (a.order ?? 500) - (b.order ?? 500));
  const drawn = new Set(FEATURES.flatMap((feature) => feature.settings ?? []).map((entry) => entry.capability));
  const switches = list.filter((entry) => !drawn.has(entry.id) && (PANES.includes(entry.pane) ? entry.pane === pane : pane === "application"));
  if (!own.length && !switches.length) return null;
  const panelOf = (id: string) => FEATURES.flatMap((feature) => feature.tiles ?? []).find((tile) => tile.capability === id && tile.panel);
  return (
    <div className="feature-settings">
      {own.map(({ render: Part }, index) => <FeatureGuard key={index} what="A part of Settings" broken={BROKEN}><Part ctx={ctx} /></FeatureGuard>)}
      {switches.length > 0 && (
        <Section title="Optional capabilities" note="Each one is off until you turn it on, and is kept on this computer.">
          {switches.map((entry) => {
            const tile = panelOf(entry.id);
            return <div key={entry.id} className="feature-switch"><CapabilitySwitch id={entry.id} />
              {tile && <button type="button" className="btn ghost small-btn" aria-label={`Open ${tile.title}`} onClick={() => ctx.open(tile.panel!)}>Open</button>}</div>;
          })}
        </Section>
      )}
    </div>
  );
}

export function FeatureSettingsPanes() {
  const ctx = useFeatureContext();
  const panes = FEATURES.flatMap((feature) => (feature.settingsPane ? [feature.settingsPane] : [])).sort((a, b) => (a.order ?? 500) - (b.order ?? 500));
  return (
    <>
      {panes.map(({ id, title, render: Part }) => (
        <section key={id} className="settings-pane" tabIndex={0} aria-labelledby={`settings-${id}`}>
          <h3 id={`settings-${id}`}>{title}</h3>
          <FeatureGuard what={title} broken={BROKEN}><Part ctx={ctx} /></FeatureGuard>
        </section>
      ))}
    </>
  );
}

function Opened({ from }: { from: "panels" | "drawers" }) {
  const ctx = useFeatureContext(), open = useOpenPanels();
  const known: Record<string, ComponentType<PanelProps>> = Object.assign({}, ...FEATURES.map((feature) => feature[from] ?? {}));
  return <>{open.map((name) => { const Panel = known[name]; return Panel ? (
    <FeatureGuard key={name} what={`The panel ${name}`} onBroken={(why) => { ctx.close(name); ctx.fail(`That panel stopped working and was closed: ${why}`); }}>
      <Panel ctx={ctx} onClose={() => ctx.close(name)} />
    </FeatureGuard>
  ) : null; })}</>;
}
export const FeaturePanels = () => <Opened from="panels" />;
export const FeatureDrawers = () => <Opened from="drawers" />;
