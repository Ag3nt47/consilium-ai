import { useCallback, useLayoutEffect, useRef, type CSSProperties } from "react";
import { CardReveal, RevealOnArrival, type CardArrivals } from "./CardReveal";
import { CardWriting } from "./typed";
import { NETRUNNER_CONTENT_START_MS, NETRUNNER_REVEAL_ACTIVE_MS } from "./card-writing.mjs";
import { commandElementId } from "./commands";

const TRANSFER_MS = 440;

export function powerShellSourceId(key: string) {
  return `${commandElementId(key)}-summary`;
}

export type PowerShellTransferItem = {
  key: string;
  agent: string;
  command: string;
  direct: boolean;
  confirmedRunning: boolean;
  outcome?: "success" | "failed" | "unknown";
};

/** A visual handoff for an existing command identity. It has no Run action or simulated output. */
export function PowerShellTransfer({ item, arrivals, motion, netrunner, readyToReveal }: {
  item: PowerShellTransferItem;
  arrivals: CardArrivals;
  motion: boolean;
  netrunner: boolean;
  readyToReveal: () => boolean;
}) {
  const row = useRef<HTMLDivElement>(null);
  const ready = useCallback(() => {
    const source = document.getElementById(powerShellSourceId(item.key));
    return readyToReveal() && (!source || getComputedStyle(source).visibility !== "hidden");
  }, [item.key, readyToReveal]);
  useLayoutEffect(() => {
    const target = row.current;
    const source = document.getElementById(powerShellSourceId(item.key));
    if (!target || !source) return;
    const measure = () => {
      const bounds = target.getBoundingClientRect();
      const anchor = source.getBoundingClientRect();
      // Start at the AI prompt's right edge, or its centre when the prompt occupies
      // the whole narrow transcript. The recipient is always on the human side.
      const right = anchor.right - bounds.left;
      const start = right < bounds.width * .8 ? right : anchor.left + anchor.width / 2 - bounds.left;
      target.style.setProperty("--transfer-start", `${Math.max(0, Math.min(bounds.width * .8, start))}px`);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(target);
    observer.observe(source);
    return () => observer.disconnect();
  }, [item.key]);

  const result = item.outcome === "success" ? "Succeeded" : item.outcome === "failed" ? "Failed" : "Finished";
  const status = item.outcome ? result : item.confirmedRunning ? "Running · waiting for output" : "Starting · waiting for the command receipt";
  return (
    <RevealOnArrival arrivals={arrivals} eventId={item.key} surface="powershell-transfer" enabled={motion && !item.outcome}
      readyToReveal={ready} activeDuration={NETRUNNER_REVEAL_ACTIVE_MS + TRANSFER_MS}>
      {(active, waiting) => (
        <div ref={row} className="powershell-transfer" data-command-transfer={item.key} data-transfer-active={active ? "true" : undefined}>
          <span className="powershell-transfer-line" aria-hidden="true" />
          <div className="powershell-transfer-expansion" data-open={!item.outcome ? "true" : undefined} aria-hidden={item.outcome ? true : undefined}>
            <div className="powershell-transfer-inner">
              <div className="powershell-transfer-card" data-reveal="message" data-reveal-speaker="human"
                data-reveal-active={active ? "true" : undefined} data-reveal-waiting={waiting ? "true" : undefined}
                style={{ "--rv-reveal-offset": `${TRANSFER_MS}ms` } as CSSProperties}>
                <CardReveal>
                  <div className="powershell-transfer-title"><CardWriting text={item.direct ? "PowerShell command" : "PowerShell execution"} enabled={active} cursor={netrunner}
                    delay={TRANSFER_MS + (netrunner ? NETRUNNER_CONTENT_START_MS : 200)} /></div>
                  <div className="muted small" role="status">{item.agent} · {status}</div>
                  {item.direct && <pre className="powershell-transfer-code"><code><CardWriting text={item.command} enabled={active} cursor={netrunner}
                    delay={TRANSFER_MS + (netrunner ? NETRUNNER_CONTENT_START_MS : 200)} /></code></pre>}
                </CardReveal>
              </div>
            </div>
          </div>
          {item.outcome && <div className="powershell-transfer-result" data-outcome={item.outcome} role="status">PowerShell · {result}</div>}
        </div>
      )}
    </RevealOnArrival>
  );
}
