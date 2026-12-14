// Message routing rules shared by the visible advanced composer and compact default mode.

/**
 * Advanced mode honors the visible AI chips, including an exhausted AI the human explicitly
 * re-enabled. A forced-off member (for example, a local model whose server is switched off) is
 * never addressed even if a stale chip selection still exists. With controlsVisible false (no
 * chip state shown) it addresses every available member except exhausted and forced-off members.
 */
export function composerTargetIds(memberIds, selectedIds, controlsVisible, exhaustedIds = [], forcedOffIds = []) {
  const members = new Set(memberIds);
  const forcedOff = new Set(forcedOffIds);
  if (controlsVisible) return selectedIds.filter((id) => members.has(id) && !forcedOff.has(id));
  const exhausted = new Set(exhaustedIds);
  return memberIds.filter((id) => !exhausted.has(id) && !forcedOff.has(id));
}

/** Hidden Discuss state must never silently turn an ordinary compact-mode message into a debate. */
export function composerRoundCount(controlsVisible, discuss, rounds) {
  return controlsVisible && discuss ? rounds : 1;
}
