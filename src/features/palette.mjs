// Ctrl/Cmd+K: the window's own commands with the features' added.

/**
 * The Control Room stands second, right under "New Conversation", so the first press of Enter does
 * what it always did. The features' commands follow the window's. An id is offered once.
 */
export function mergeCommands(own, room, features) {
  const seen = new Set();
  return [...own.slice(0, 1), ...room, ...own.slice(1), ...features].filter((command) => {
    if (seen.has(command.id)) return false;
    seen.add(command.id);
    return true;
  });
}

/** The commands a feature's tiles give by themselves: one to open each. */
export function tileCommands(tiles, open) {
  return tiles.filter((tile) => tile.panel || tile.open).map((tile) => ({
    id: tile.id, name: tile.title, hint: tile.note, run: () => open(tile),
  }));
}
