import { useFeatureContext } from "../hub";
import { Lamp } from "../kit/Badge";
import { countStates } from "../tiles.mjs";
import { useRoomTiles } from "./room-tiles";

/** The way in from the sidebar. It says what needs the person and what is at work before it is opened. */
export function RoomButton() {
  const ctx = useFeatureContext();
  const counts = countStates(useRoomTiles(ctx).tiles.map(({ state }) => state));
  return (
    <button type="button" className="btn wide room-open" aria-haspopup="dialog" onClick={() => ctx.open("control-room")}
      title="Every capability in one place: what is on, what is working and what needs you">
      <span className="room-open-name">Control Room</span>
      {counts.needs > 0 && <span className="room-open-count" data-kind="needs"><Lamp tone="warn" />{counts.needs}<span className="visually-hidden"> need you</span></span>}
      {counts.working > 0 && <span className="room-open-count" data-kind="working"><Lamp tone="busy" />{counts.working}<span className="visually-hidden"> working</span></span>}
    </button>
  );
}
