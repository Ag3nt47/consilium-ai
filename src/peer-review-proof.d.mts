export type PeerCloudReviewProof = {
  invitation: string;
  item: { event_id: string; index: number; kind: "request" | "command"; digest: string; sender: string };
  reviewer: string;
  action: "approve" | "deny";
  completed: true;
  quote: string;
};
export function peerCloudReviewProof(event: { sender: string; kind: string; text: string; via?: string | null; source_event?: string | null }): PeerCloudReviewProof | null;
export function distinctReviewAgents(sender: unknown, reviewer: unknown): boolean;
