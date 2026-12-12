// Message routing rules shared by the visible advanced composer and compact default mode.

/**
 * Advanced mode honors the visible AI chips, including an exhausted AI the human explicitly
 * re-enabled. With controlsVisible false (no chip state shown) it addresses every available member.
 */
export function composerTargetIds(memberIds, selectedIds, controlsVisible, exhaustedIds = []) {
  const members = new Set(memberIds);
  if (controlsVisible) return selectedIds.filter((id) => members.has(id));
  const exhausted = new Set(exhaustedIds);
  return memberIds.filter((id) => !exhausted.has(id));
}

/** Hidden Discuss state must never silently turn an ordinary compact-mode message into a debate. */
export function composerRoundCount(controlsVisible, discuss, rounds) {
  return controlsVisible && discuss ? rounds : 1;
}
