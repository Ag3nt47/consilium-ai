import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Drawer, EmptyState } from "../kit";
import type { PanelProps } from "../registry";
import { freeze, liveRuns } from "./api";
import { howLong, inOrder, type LiveRun } from "./runs.mjs";

export function TerminalDrawer({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("terminal_watch");
  const [all, setAll] = useState(false);
  const { data, error } = useEngine(() => liveRuns({ conversation: all ? null : ctx.conversation, lines: true }), "terminal_watch/changed", [all, ctx.conversation, on]);
  const [now, setNow] = useState(Date.now());
  const runs = inOrder(data ?? []);
  const working = runs.some((run) => run.ended === null);
  useEffect(() => {
    if (!working) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [working]);
  const nameOf = (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
  return (
    <Drawer title="Live terminal" note="Commands and what they print, on this computer. Nothing here is saved." className="terminal-drawer" onClose={onClose}
      actions={<button type="button" className="btn ghost small-btn" onClick={() => ctx.open("freeze")}>Freeze controls</button>}>
      {!on && <CapabilitySwitch id="terminal_watch" />}
      <label className="toggle"><input type="checkbox" checked={all} onChange={(event) => setAll(event.target.checked)} /> Show every conversation</label>
      {error && <p className="kit-error" role="alert">The runs could not be read: {error}</p>}
      {runs.map((run) => <Terminal key={run.id} run={run} name={nameOf(run.agent)} now={now} elsewhere={all && run.conversation !== ctx.conversation} fail={ctx.fail} />)}
      {data && !runs.length && <EmptyState title="Nothing is running.">{on ? "The next command an AI runs appears here as it starts." : "Turn it on above to see commands and their output."}</EmptyState>}
    </Drawer>
  );
}

function Terminal({ run, name, now, elsewhere, fail }: { run: LiveRun; name: string; now: number; elsewhere: boolean; fail: (message: string) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  const last = run.lines[run.lines.length - 1]?.n;
  // Stay at the newest line, unless the person scrolled up to read.
  useLayoutEffect(() => { if (follow.current && box.current) box.current.scrollTop = box.current.scrollHeight; }, [last]);
  const running = run.ended === null;
  const title = run.what === "box" ? `Command box from ${name}` : run.what === "beside" ? `${name}, background work` : name;
  return (
    <section className="terminal" aria-label={title}>
      <header>
        <strong>{title}</strong>{elsewhere && <span className="kit-note">{run.conversation ? "another conversation" : "no conversation"}</span>}
        <Badge tone={running ? "busy" : "off"} mark>{running ? howLong(now - run.started) : "Ended"}</Badge>
        {running && run.what !== "beside" && <button type="button" className="btn ghost small-btn" onClick={() => void freeze({ conversation: run.conversation, agent: run.what === "turn" ? run.agent : null, run: run.what === "box" ? run.id : null, action: "interrupt" }).catch((reason) => fail(sentence(reason)))}
          aria-label={`Interrupt ${title}`}>Interrupt</button>}
      </header>
      {run.lines.length > 0 ? (
        <div ref={box} className="terminal-lines" tabIndex={0} role="log" aria-label={`Output of ${title}`} aria-live="off"
          onScroll={(event) => { const at = event.currentTarget; follow.current = at.scrollHeight - at.scrollTop - at.clientHeight < 24; }}>
          {run.lines.map((line) => <div key={line.n} data-from={line.from}>{line.text || " "}</div>)}
        </div>
      ) : <p className="kit-note">{run.command ? <code>{run.command}</code> : run.program ? "It has not run a command yet." : "It answers without a program on this computer."}</p>}
    </section>
  );
}
