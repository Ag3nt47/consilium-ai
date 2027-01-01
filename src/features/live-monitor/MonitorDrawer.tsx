import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, senderName, type LinkStatus } from "../../api";
import type { McpView } from "../../mcp.mjs";
import { Badge, DataTable, Drawer, EmptyState, Lamp, Section } from "../kit";
import type { PanelProps } from "../registry";
import { hearPeers, rate, summary, time } from "./measure.mjs";
import { LiveControls } from "./LiveControls";
import { createMonitorPollers } from "./poll.mjs";
import { measured, since } from "./store";

const WIDTH = "consilium.live-monitor.width", LEAST = 360, MOST = 900;
const fit = (width: number) => Math.round(Math.min(MOST, Math.max(LEAST, width)));
const saved = () => { try { return fit(Number(localStorage.getItem(WIDTH)) || 460); } catch { return 460; } };

/** Round trips over the last minutes. A gap is a moment without a connection. */
function Trace({ values, label }: { values: (number | null)[]; label: string }) {
  const most = Math.max(1, ...values.map((value) => value ?? 0));
  const path = values.map((value, at) => (value === null ? "" : `${at && values[at - 1] !== null ? "L" : "M"}${(at / 59) * 100} ${23 - (value / most) * 20}`)).join("");
  return <svg className="monitor-trace" viewBox="0 0 100 24" preserveAspectRatio="none" role="img" aria-label={label}><path d={path} /></svg>;
}

export function MonitorDrawer({ ctx, onClose }: PanelProps) {
  const [now, setNow] = useState(Date.now);
  const [link, setLink] = useState<LinkStatus | null>(null);
  const [tools, setTools] = useState<McpView | null>(null);
  const [trips, setTrips] = useState<Record<string, (number | null)[]>>({});
  const [linkFailed, setLinkFailed] = useState("");
  const [toolsFailed, setToolsFailed] = useState("");
  const [width, setWidth] = useState(saved);
  const held = useRef<number | null>(null), edge = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { edge.current?.closest<HTMLElement>(".monitor")?.style.setProperty("--monitor-width", `${width}px`); }, [width]);

  // Once a second and never oftener, however many signals arrive; not at all in a hidden window.
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) setNow(Date.now()); }, 1000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    return createMonitorPollers({ link: api.linkStatus, tools: api.mcpServers }, result => {
      if (result.source === "link") {
        if (result.ok) {
          setLink(result.value);
          setTrips(seen => hearPeers(seen, result.value.peers));
          setLinkFailed("");
        } else setLinkFailed(result.error);
      } else if (result.ok) {
        setTools(result.value);
        setToolsFailed("");
      } else setToolsFailed(result.error);
    }, window, 5000, () => !document.hidden);
  }, []);
  const resize = (next: number) => { const value = fit(next); setWidth(value); try { localStorage.setItem(WIDTH, String(value)); } catch { /* It fits again for this visit only. */ } };

  const state = measured(), working = Object.values(state.working), name = (agent: string) => senderName(agent, [...ctx.agents]);
  const servers = tools?.servers ?? [];
  return (
    <Drawer title="Live monitor" note={`Measured in this window since ${new Date(since).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}. Measurements stay in memory.`} className="monitor" onClose={onClose}>
      <div ref={edge} className="monitor-edge" role="separator" aria-orientation="vertical" aria-label="Width of the monitor" aria-valuenow={width} aria-valuemin={LEAST} aria-valuemax={MOST} tabIndex={0}
        onPointerDown={(event) => { held.current = event.clientX + width; event.currentTarget.setPointerCapture(event.pointerId); }}
        onPointerMove={(event) => { if (held.current !== null) resize(held.current - event.clientX); }}
        onPointerUp={() => { held.current = null; }} onPointerCancel={() => { held.current = null; }}
        onKeyDown={(event) => { const step = event.key === "ArrowLeft" ? 20 : event.key === "ArrowRight" ? -20 : 0; if (step) { event.preventDefault(); resize(width + step); } }} />
      <LiveControls key={ctx.conversation} ctx={ctx} />
      <Section title="Writing now">
        {working.length ? <ul className="monitor-now">{working.map((one) => {
          const speed = rate(one, now);
          return <li key={`${one.conversation} ${one.agent}`}><Lamp tone={one.first === null ? "busy" : "good"} /><b>{name(one.agent)}</b>
            <span>{one.first === null ? `no words yet, ${time(now - one.began)}` : `${speed === null ? "writing" : `${Math.round(speed)} characters a second`} · ${one.length.toLocaleString()} so far`}</span></li>;
        })}</ul> : <EmptyState title="Nobody is writing">Ask something, and each AI shows here with its speed. An AI that sends its answer in one piece has no speed.</EmptyState>}
      </Section>
      <Section title="How long answers take">
        <DataTable caption="Times of the last answers" rows={summary(state)} rowKey={(row) => row.agent} firstSort={{ column: "whole", direction: "descending" }} empty="No answer has finished since this window opened."
          columns={[
            { id: "agent", label: "AI", sort: (row) => name(row.agent), render: (row) => name(row.agent) },
            { id: "count", label: "Answers", figure: true, sort: (row) => row.count, render: (row) => row.count },
            { id: "first", label: "First words", figure: true, sort: (row) => row.first, render: (row) => time(row.first) },
            { id: "whole", label: "Whole", figure: true, sort: (row) => row.whole, render: (row) => time(row.whole) },
            { id: "slowest", label: "Slowest", figure: true, sort: (row) => row.slowest, render: (row) => time(row.slowest) },
          ]} />
        <p className="muted small">The middle of the last 20 answers of each AI.</p>
      </Section>
      <Section title="Connectors">
        {servers.length ? <ul className="monitor-now">{servers.map((server) => <li key={server.name}><Lamp tone={server.state === "running" ? "good" : server.state === "refused" || server.state === "stopped" ? "bad" : server.state === "starting" ? "busy" : "off"} /><b>{server.name}</b>
          <span>{server.state}</span>{server.restarts > 0 && <Badge tone="warn">{`started again ${server.restarts === 1 ? "once" : `${server.restarts} times`}`}</Badge>}</li>)}</ul>
          : <p className="muted small">{tools ? "No connector is set up." : "Not read yet."}</p>}
      </Section>
      <Section title="Computers">
        {link?.peers.length ? <ul className="monitor-now">{link.peers.map((peer) => <li key={peer.node_id}><Lamp tone={peer.connected ? "good" : "off"} /><b>{peer.name}</b>
          <span>{peer.connected ? `${time(peer.rtt_ms)} there and back` : "not connected"}{peer.queued > 0 && ` · ${peer.queued} waiting to be sent`}</span>
          <Trace values={trips[peer.node_id] ?? []} label={`Round trips to ${peer.name} while this has been open`} /></li>)}</ul>
          : <p className="muted small">{link ? "No other computer is linked." : "Not read yet."}</p>}
      </Section>
      {linkFailed && <p role="alert" className="monitor-failed">Could not read linked computers: {linkFailed}</p>}
      {toolsFailed && <p role="alert" className="monitor-failed">Could not read connectors: {toolsFailed}</p>}
    </Drawer>
  );
}
