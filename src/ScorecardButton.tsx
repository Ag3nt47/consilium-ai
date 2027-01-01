import { useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { AgentInfo } from "./api";
import { later } from "./later";
import "./scorecard-panel.css";

const Scorecard = later(() => import("./Scorecard").then((module) => module.Scorecard));

/**
 * The way in, beside the usage figures: a button that opens the scorecard over whatever it sits
 * in. The scorecard is drawn at the top of the page, so the window it was opened from neither
 * clips it nor closes under it.
 */
export function ScorecardButton({ conversation, members, agents, selected }: {
  conversation: string | null;
  members: readonly AgentInfo[];
  agents: readonly AgentInfo[];
  selected?: readonly string[];
}) {
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        ref={button}
        aria-haspopup="dialog"
        className="btn ghost"
        title="Show what each AI in this council has done on this computer: turns, time to answer, tokens, tasks and command boxes"
        onClick={() => setOpen(true)}
      >
        Scorecard
      </button>
      {open && createPortal(
        <Scorecard conversation={conversation} members={members} agents={agents} selected={selected} onClose={() => { setOpen(false); button.current?.focus({ preventScroll: true }); }} />,
        document.body,
      )}
    </>
  );
}
