import { partsOf, type PlaceName } from "./feature";
import type { TrackInfo } from "./generated/song";

/** What the features have for a place on the page. */
export const Place = ({ name, track }: { name: PlaceName; track: TrackInfo | undefined }) =>
  partsOf(name).map(({ Part }, i) => <Part key={i} track={track} />);
