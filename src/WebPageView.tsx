import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, IN_APP, onWebPane } from "./api";
import { stopBrowser } from "./features/web-agent/api";
import { webPaneNotice, webPanePlace } from "./web-pane-place.mjs";

/** How often a pane checks that its page is still in the right place and nothing is in front of it. */
const FOLLOW_MS = 150;

// One request at a time: a page must be closed before the same address is opened again.
let line: Promise<unknown> = Promise.resolve();
function inTurn<T>(run: () => Promise<T>): Promise<T> {
  const result = line.then(run);
  line = result.catch(() => undefined);
  return result;
}

// Pages outlive a reload of Consilium's own page, which would leave them with no pane under them.
if (IN_APP) void inTurn(() => api.webPaneClose(null)).catch(() => undefined);

/**
 * A web page in a web view of its own, laid over this element. `fallback` is drawn instead where
 * the computer cannot do that. The page ends with the element; its sign-in is kept.
 */
export default function WebPageView({ url, fallback, onAddress, onFramed }: {
  url: string;
  fallback: ReactNode;
  /** The page moved to another address. */
  onAddress: (url: string) => void;
  /** Whether the fallback is what is drawn. */
  onFramed: (framed: boolean) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<"native" | "iframe">(IN_APP ? "native" : "iframe");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** What an AI is doing in this page, after the person approved it (web_agent/pane.rs). */
  const [agent, setAgent] = useState("");

  useEffect(() => onFramed(state === "iframe"), [state, onFramed]);

  useEffect(() => {
    if (state !== "native") return;
    let live = true;
    let sent = "";
    const follow = () => {
      const element = host.current;
      if (!live || !element) return;
      const rect = element.getBoundingClientRect();
      const place = webPanePlace(rect, { width: window.innerWidth, height: window.innerHeight },
        (x, y) => element.contains(document.elementFromPoint(x, y)));
      const next = JSON.stringify(place);
      if (next === sent) return;
      // Nothing to hide before the page has been shown once.
      if (!place && !sent) return;
      sent = next;
      void inTurn(() => (live ? api.webPanePlace(url, place) : Promise.resolve(true)))
        .then((native) => { if (live && !native) setState("iframe"); })
        .catch((reason) => {
          if (!live) return;
          live = false;
          setError(String(reason));
        });
    };
    follow();
    const timer = window.setInterval(follow, FOLLOW_MS);
    window.addEventListener("resize", follow);
    window.addEventListener("scroll", follow, true);
    return () => {
      live = false;
      window.clearInterval(timer);
      window.removeEventListener("resize", follow);
      window.removeEventListener("scroll", follow, true);
      void inTurn(() => api.webPaneClose(url)).catch(() => undefined);
    };
  }, [state, url]);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void onWebPane((event) => {
      if (!live || event.pane !== url) return;
      if (event.kind === "agent") setAgent(event.url);
      else if (event.kind === "loading" || event.kind === "loaded") {
        if (event.url.startsWith("https://")) onAddress(event.url);
        if (event.kind === "loading") setNotice(null);
      } else {
        setNotice(webPaneNotice(event.kind, event.url));
      }
    }).then((unlisten) => { if (live) stop = unlisten; else unlisten(); });
    return () => { live = false; stop?.(); };
  }, [url, onAddress]);

  if (state === "iframe") return <>{fallback}</>;
  return (
    <>
      <div ref={host} className="project-workspace-web-view" role={error ? "alert" : undefined}>
        {error ?? "The page is hidden while something is in front of it or this pane is partly out of view."}
      </div>
      {agent && (
        <small className="project-workspace-address-note" role="status">
          An AI is using this page. {agent}{" "}
          <button type="button" className="link" onClick={() => void stopBrowser({ key: `pane:${url}` }).catch(() => undefined)}>Stop</button>
        </small>
      )}
      {notice && <small className="project-workspace-address-note" role="status">{notice}</small>}
    </>
  );
}
