// One emblem for updates from GitHub: GitHub's mark, joined by a download arrow while a release is
// being downloaded. It pulses while Consilium is checking GitHub and glows while it downloads, so
// a background update is visible without opening Settings.

export type UpdatePhase = "checking" | "downloading";
/** How the emblem is drawn: a phase, or "still" for the plain mark on the update button. */
export type EmblemLook = UpdatePhase | "still";

/** What the emblem says, for its tooltip and for screen readers. */
export function updateEmblemLabel(phase: EmblemLook, version?: string | null): string {
  return phase === "downloading"
    ? `Downloading Consilium ${version || "update"} from GitHub`
    : phase === "checking"
      ? "Checking GitHub for a new Consilium version"
      : "Consilium updates come from GitHub";
}

// The GitHub mark from Octicons (MIT, see THIRD_PARTY_NOTICES.md), on a 16-unit grid.
const GITHUB_MARK =
  "M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 " +
  "0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 " +
  "0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 " +
  "1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55" +
  "-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 " +
  "1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z";

export function UpdateEmblem({ phase, version, className }: { phase: EmblemLook; version?: string | null; className?: string }) {
  const label = updateEmblemLabel(phase, version);
  return (
    <span
      className={`update-emblem update-emblem-${phase}${className ? ` ${className}` : ""}`}
      role="img"
      aria-label={label}
      title={label}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
        <path className="update-emblem-mark" transform="translate(0.5 0.5) scale(1.1875)" d={GITHUB_MARK} />
        {phase === "downloading" && (
          <g className="update-emblem-download">
            <circle className="update-emblem-badge" cx="17.5" cy="17.5" r="6" />
            <g className="update-emblem-arrow">
              <path d="M17.5 13.9v4.6M15.4 16.5l2.1 2.1 2.1-2.1" />
            </g>
            <path className="update-emblem-tray" d="M15 20.8h5" />
          </g>
        )}
      </svg>
    </span>
  );
}
