import { useCallback, useEffect, useRef, useState } from "react";
import { api, onEvent, type ChatEvent } from "./api";
import { commandElementId } from "./commands";
import { callAnswer, callHead, isLocalMcpRequest, isMcpCall, mcpRef, parseMcpCall, type McpCallView } from "./mcp.mjs";
import "./mcp.css";

export { isMcpCall };

/** How often a call that is running is asked about, for a box that did not start it itself. */
const RUNNING_POLL_MS = 2_000;

/**
 * An `mcp` box in an AI's message: one call of a tool of an MCP server the person switched on.
 * It shows the server, the tool and the arguments in full, and Run and Deny, as a command box
 * does. What it shows and whether it can run come from `mcp.rs`, which reads the stored message:
 * nothing shown here is sent back to decide anything.
 */
export default function McpCallBox({ event, code, index }: { event: ChatEvent; code: string; index: number }) {
  const key = `${event.id}#${index}`;
  const asks = isLocalMcpRequest(event);
  const [view, setView] = useState<McpCallView>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const mounted = useRef(true);
  // Set again on every mount: in development React mounts a component twice.
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const read = useCallback(() => {
    if (!asks) return;
    api.mcpCall(event.conversation, event.id, index)
      .then((next) => { if (mounted.current) setView(next); })
      .catch((failure) => { if (mounted.current) setError(String(failure)); });
  }, [asks, event.conversation, event.id, index]);
  useEffect(read, [read]);

  // The human's Ran or Denied message for this call, from this window or another, settles the box.
  useEffect(() => {
    if (!asks) return;
    const reference = mcpRef(event.id, index);
    const stop = onEvent((arrived) => {
      if (arrived.conversation === event.conversation && arrived.text.includes(reference)) read();
    });
    return () => { void stop.then((unlisten) => unlisten()); };
  }, [asks, event.conversation, event.id, index, read]);

  // The stored call as the back end read it; before it answers, or where it will not, the box's own text.
  const shown = view?.server ? view : parseMcpCall(code);
  // Run is never offered for something whose server, tool and arguments cannot be shown in full.
  const status = view?.status === "waiting" && !shown ? "invalid" : view?.status;
  useEffect(() => {
    if (status !== "running" || busy) return;
    const timer = window.setInterval(read, RUNNING_POLL_MS);
    return () => window.clearInterval(timer);
  }, [status, busy, read]);

  async function decide(run: boolean) {
    setBusy(true);
    setError("");
    try {
      await (run ? api.runMcpCall(event.conversation, event.id, index) : api.denyMcpCall(event.conversation, event.id, index));
    } catch (failure) {
      if (mounted.current) setError(`${run ? "The call was not made" : "Couldn't deny it"}: ${failure}`);
    } finally {
      if (mounted.current) setBusy(false);
      read();
    }
  }

  const answer = callAnswer(status);
  return (
    <div id={commandElementId(key)} className="command-box mcp-call-box">
      <div className="command-head">
        <span className="command-lang">{callHead(asks ? status : undefined)}</span>
        <span className="command-actions">
          {answer ? (
            <span className={`request-answer ${status === "ran" ? "approved" : status === "denied" ? "denied" : "unknown"}`}>{answer}</span>
          ) : status === "waiting" || status === "running" ? (
            <>
              <button type="button" className="btn small-btn approve" disabled={busy || status === "running"} onClick={() => void decide(true)}
                title="Call this tool with exactly these arguments. What it returns goes back to the AI that asked.">
                {busy || status === "running" ? "Running…" : "Run"}
              </button>
              <button type="button" className="btn small-btn deny" disabled={busy || status === "running"} onClick={() => void decide(false)}
                title="Tell the AI not to call this tool.">
                Deny
              </button>
            </>
          ) : null}
        </span>
      </div>
      {shown ? (
        <>
          <div className="mcp-call-summary">
            <strong>{shown.server === "aurelia" && shown.tool === "gods_eye_view" ? "Aurelia · God’s Eye View" : `${shown.server} · ${shown.tool}`}</strong>
            {shown.server === "aurelia" && shown.tool === "gods_eye_view" && status === "waiting" &&
              <span>Run sends this query to Aurelia. Its reply will be saved in the chat and shared with the requesting AI.</span>}
            {view?.description && <span>The server describes it as: {view.description}</span>}
          </div>
          <pre className="mcp-call-arguments" aria-label="Arguments">{shown.arguments}</pre>
        </>
      ) : (
        <pre className="mcp-call-arguments">{code}</pre>
      )}
      {view?.problem && <div className="mcp-call-note">{view.problem}</div>}
      {error && <div className="mcp-call-note" role="alert">{error}</div>}
    </div>
  );
}
