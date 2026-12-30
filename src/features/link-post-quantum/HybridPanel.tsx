import { useEffect } from "react";
import { useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { hybridView, type Peer } from "./api";
import { protection } from "./peers.mjs";

export function HybridPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("link_post_quantum");
  const { data, error, refresh } = useEngine(() => hybridView(), "link_post_quantum/*");
  // A session ends and begins without a word to this panel, and a change of the switch renews them all.
  useEffect(() => { const timer = window.setInterval(() => void refresh(), 3_000); return () => window.clearInterval(timer); }, [refresh]);
  const columns: Column<Peer>[] = [
    { id: "name", label: "Computer", sort: (peer) => peer.name, render: (peer) => peer.name },
    { id: "state", label: "This session", render: (peer) => { const said = protection(peer, on); return <Badge tone={said.tone} mark>{said.text}</Badge>; } },
    { id: "note", label: "", render: (peer) => protection(peer, on).note },
  ];
  return (
    <Dialog title="Post-quantum link" note="For what is recorded today and could be opened years from now." onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => { ctx.openSettings("connections"); onClose(); }}>Linked computers</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="link_post_quantum" />
      {error && <p className="kit-error" role="alert">The link could not be read: {error}</p>}
      <Section title="Sessions now" note="The switch renews every session at once. Messages that were on their way are sent again.">
        <DataTable caption="Linked computers and their sessions" columns={columns} rows={data?.peers ?? []} rowKey={(peer) => peer.node_id}
          empty={!data ? "Reading…" : <EmptyState title={data.link_on ? "No computer is linked yet." : "Linked computers are off."}>Link one in Settings, Connections.</EmptyState>} />
      </Section>
      <p className="kit-note">Both ML-KEM-768 and X25519 would have to be broken to read a protected session. The pairing itself still rests on elliptic curves: whoever breaks it one day could pose as one of your computers from then on, but not read these sessions.</p>
    </Dialog>
  );
}
