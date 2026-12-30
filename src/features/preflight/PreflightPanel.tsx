import { useMemo, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, type Tone } from "../kit";
import { seconds, typedNumber } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { preflightView, runChecks, saveRules, type Report, type Rules } from "./api";

const OUTCOMES: Record<Report["outcome"], [string, Tone]> = { passed: ["Passed", "good"], sent_back: ["Failed, and went back", "warn"], gave_up: ["Failed", "bad"], nothing: ["Nothing to check", "off"] };

export function PreflightPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("cloud_preflight");
  const { data, error, refresh } = useEngine(() => preflightView({ conversation: ctx.conversation }), "preflight/changed", [ctx.conversation]);
  const [tokens, setTokens] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const [problem, setProblem] = useState("");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const save = async (rules: Partial<Rules>) => { setProblem(""); try { await saveRules({ rules: { ...data!.rules, ...rules } }); setTokens(null); await refresh(); } catch (reason) { setProblem(sentence(reason)); } };
  const saveTokens = () => {
    if (tokens === null) return;
    const most = typedNumber(tokens);
    if (Number.isNaN(most)) setProblem("Use a whole number of tokens, or leave it empty."); else void save({ tokens: most });
  };
  return (
    <Dialog title="Check a cloud AI's work" note="The project's own checks, and Consilium's reading of every changed and every new file." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <KeepFocus />
      <CapabilitySwitch id="cloud_preflight" />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {data && (
        <>
          <Section title="When a check fails">
            <div className="measure-fields">
              <label className="measure-field"><span>Send it back</span><select value={data.rules.tries} onChange={(event) => void save({ tries: Number(event.target.value) })}>{[0, 1, 2, 3, 4, 5].map((times) => <option key={times} value={times}>{times === 0 ? "Never, only tell me" : times === 1 ? "Once" : `At most ${times} times`}</option>)}</select></label>
              <label className="measure-field"><span>Stop after this many tokens for one request</span><input inputMode="numeric" placeholder="No limit" value={tokens ?? data.rules.tokens?.toString() ?? ""} onChange={(event) => setTokens(event.target.value)} onBlur={saveTokens} onKeyDown={(event) => { if (event.key === "Enter") saveTokens(); }} /></label>
            </div>
          </Section>
          <Section title="In this conversation">
            {!data.has_folder ? <EmptyState title="No project folder.">Choose one for this conversation, and its checks are listed here.</EmptyState>
              : !data.checks.length ? <EmptyState title="Consilium knows no check for this project.">List your own in .consilium/checks.txt, one command a line.</EmptyState> : (
                <>
                  <p>{data.auto_run ? "Auto-run is on here, so these run by themselves after a cloud AI's work:" : "Auto-run is off here, so nothing runs by itself. These would run:"}</p>
                  <pre className="measure-text" data-code>{data.checks.join("\n")}</pre>
                  {asking ? <ApprovalRow title="Run these checks now?" exact={data.checks.join("\n")} why={`In the project folder${ctx.workspace ? ` ${ctx.workspace}` : ""}. They are commands of the project itself.`} approve="Run once" deny="Not now"
                    onOnce={async () => { await runChecks({ conversation: ctx.conversation!, checks: data.checks }); setAsking(false); await refresh(); }} onDeny={() => setAsking(false)} />
                    : <div className="kit-row"><button type="button" className="btn" disabled={!on || data.running || ctx.busy || !ctx.conversation} onClick={() => setAsking(true)}>{data.running ? "Checking…" : "Run them now"}</button></div>}
                </>
              )}
          </Section>
          <Section title="Results here">
            {data.results.length ? (
              <ul className="measure-list">{data.results.map((one) => (
                <li key={one.ts}>
                  <div className="measure-line"><Badge tone={OUTCOMES[one.outcome][1]} mark>{OUTCOMES[one.outcome][0]}</Badge><strong>{nameOf(one.agent)}</strong><span>{seconds(one.took_ms)}</span><time dateTime={new Date(one.ts).toISOString()}>{dateAndTime(one.ts)}</time></div>
                  {one.checks.length > 0 && <p>{one.checks.join(", ")}</p>}
                  {one.evidence && <pre className="measure-text" data-code>{one.evidence}</pre>}
                  {one.skipped.length > 0 && <p className="kit-note">Not counted: {one.skipped.join(", ")}.</p>}
                </li>
              ))}</ul>
            ) : <EmptyState title="Nothing checked yet." />}
          </Section>
        </>
      )}
    </Dialog>
  );
}
