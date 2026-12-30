// Every tile there is, with the state it shows now: the features' own, and one for each switch of
// the engine that no feature has drawn.
import { useMemo, useSyncExternalStore } from "react";
import { FEATURES } from "../all";
import { useCapabilities } from "../capabilities";
import type { FeatureContext, Tile } from "../registry";
import { readReports, subscribeReports } from "../tile-reports";
import { STATIONS, stationOfPane, tileState, type ShownState } from "../tiles.mjs";

export interface ShownTile { tile: Tile; state: ShownState }
// Asked for and not kept as a constant: this file is read while the features are still being collected.
const featureTiles = (): Tile[] => FEATURES.flatMap((feature) => feature.tiles ?? []);

export function useRoomTiles(ctx: FeatureContext): { tiles: ShownTile[]; error: string } {
  const switches = useCapabilities();
  const reports = useSyncExternalStore(subscribeReports, readReports);
  const tiles = useMemo(() => {
    const own = featureTiles(), drawn = new Set(own.map((tile) => tile.capability));
    const others: Tile[] = switches.list.filter((entry) => !drawn.has(entry.id))
      .map((entry) => ({ id: entry.id, title: entry.title, note: entry.note, station: stationOfPane(entry.pane), capability: entry.id }));
    const place = new Map(STATIONS.map((station, index) => [station.id, index]));
    return [...own, ...others].sort((a, b) => place.get(a.station)! - place.get(b.station)! || (a.order ?? 500) - (b.order ?? 500) || a.title.localeCompare(b.title));
  }, [switches.list]);
  const shown = useMemo(() => tiles.map((tile) => {
    const entry = switches.list.find((one) => one.id === tile.capability);
    return {
      tile,
      state: tileState({
        capability: tile.capability ? { on: entry?.on ?? false, saving: switches.saving[tile.capability], known: entry !== undefined } : null,
        reported: reports[tile.id], own: tile.state?.(ctx),
      }),
    };
  }), [tiles, switches, reports, ctx]);
  return { tiles: shown, error: switches.error };
}
