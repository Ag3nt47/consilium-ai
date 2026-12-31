export interface SettingPlace {
  /** The id of the heading of its pane. */
  pane: string;
  paneTitle: string;
  label: string;
  /** The words that explain it. */
  more: string;
}
export function findSettings<Place extends SettingPlace>(query: string, places: readonly Place[]): Place[];
