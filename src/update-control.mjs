// The unified update button across all OSes: what it shows and what a click does, from what is
// known about updates right now. Consilium used to show a banner, a Request App Update button, an
// Apply Now button and an Update Now button next to each other; this is the single place they
// became. Pure, so the order of the states is tested without a window.

/** A version as people read it: "v0.3.65" and "0.3.65" are both "0.3.65". */
function plain(version) {
  return String(version || "").replace(/^v/i, "");
}

export function updateControl({ updating, staged, screenUpdate, phase, downloading, available }) {
  if (updating) {
    return { label: "Updating…", title: "Installing the update. Consilium restarts by itself.", action: null, emblem: "still", tone: "ready" };
  }
  if (staged) {
    const version = plain(staged);
    return {
      label: `Update Now · ${version}`,
      title: `Install ${version} and restart. The AIs pause and their work resumes after the restart.`,
      action: "install",
      emblem: "still",
      tone: "ready",
    };
  }
  if (phase === "downloading") {
    const version = plain(downloading) || "update";
    return { label: `Downloading ${version}…`, title: `Downloading Consilium ${version} from GitHub`, action: null, emblem: "downloading", tone: "busy" };
  }
  if (phase === "checking") {
    return { label: "Checking GitHub…", title: "Checking GitHub for a new Consilium version", action: null, emblem: "checking", tone: "busy" };
  }
  if (screenUpdate) {
    return {
      label: "Apply screen update",
      title: "Load the new screen in place, with no restart. The AIs keep working; if the new screen doesn't start, the previous one comes back by itself.",
      action: "install",
      emblem: "still",
      tone: "ready",
    };
  }
  if (available) {
    const version = plain(available.version);
    return available.unreleased
      ? { label: `${version} on GitHub`, title: `Version ${version} is on GitHub but has no installer yet. Click to open it there.`, action: "open", emblem: "still", tone: "idle" }
      : { label: `${version} available`, title: `Consilium ${version} is on GitHub but isn't downloaded yet. Click to try the download again.`, action: "check", emblem: "still", tone: "idle" };
  }
  return { label: "Check for update", title: "Check GitHub for a newer Consilium release now", action: "check", emblem: "still", tone: "idle" };
}
