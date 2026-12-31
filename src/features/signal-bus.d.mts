export const SIGNAL_EVENT: "consilium://signal";
export interface SignalBus {
  on(topic: string, hear: (payload: unknown, topic: string) => void): () => void;
  deliver(message: unknown): number;
}
export function createSignalBus(): SignalBus;
