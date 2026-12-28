import "./transfer-mark.css";

export type TransferState = "checking" | "downloading" | "failed" | "ready" | "installing" | "installed";

const labels: Record<TransferState, string> = {
  checking: "Checking for updates", downloading: "Downloading", failed: "Download failed",
  ready: "Download verified, ready to install", installing: "Installing", installed: "Installed",
};

/** Keep the shape meaningful with motion disabled or without colour. */
export function TransferMark({ state, detail }: { state?: TransferState | null; detail?: string }) {
  if (!state) return null;
  const title = detail || labels[state];
  return <span className="transfer-mark" data-transfer={state} role="img" aria-label={title} title={title}>
    <svg aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2.3"
      strokeLinecap="round" strokeLinejoin="round">
      <path d={state === "downloading" ? "M10 2v12m-5-5 5 5 5-5M3 17h14"
        : state === "failed" ? "M4 4l12 12M4 16 16 4"
        : state === "checking" || state === "installing" ? "M17 9A7 7 0 1 0 13 16M17 4v5h-5"
        : "M3 10l5 5L17 5"} />
    </svg>
  </span>;
}
