import { useCapability } from "../capabilities";
import type { FeatureContext } from "../registry";

/** Opens the list of answers to rate. It is there only while ratings are on and there is a conversation. */
export function RateAnswer({ ctx }: { ctx: FeatureContext }) {
  const { on } = useCapability("private_ratings");
  if (!on || !ctx.conversation) return null;
  return <button type="button" className="btn small-btn" title="Say which answers here were good" onClick={() => ctx.open("private-ratings")}>Rate</button>;
}
