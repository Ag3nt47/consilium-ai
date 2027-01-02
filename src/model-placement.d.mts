export type PlacementWeightEdit = { model: string; runner: string; value: string };

export function placementWeights(
  models: readonly { id: string; model: string; runner: string }[],
  ollamaModels: readonly { name: string; size: number }[],
  edits: ReadonlyMap<string, PlacementWeightEdit>,
): Map<string, string>;

export type WholeModelRequest = {
  id: string;
  name?: string;
  /** Complete weight-file size; it is never divided between hosts. */
  weightsGiB: number;
  runtimeMemoryGiB?: number;
  /** Any one runner may satisfy the model, for example `ollama` or `llama-server`. */
  runners?: string[];
  operatingSystems?: string[];
  architectures?: string[];
};

export type ModelHostCapacity = {
  id: string;
  name: string;
  availableMemoryGiB: number;
  /** Estimate only; overrides the model’s default runtime allowance for this host. */
  runtimeMemoryGiB?: number;
  runners: string[];
  os?: string;
  architecture?: string;
  /** The local host is available without a peer connection. */
  local?: boolean;
  /** Remote hosts must be authenticated and connected to be eligible. */
  connected?: boolean;
  enabled?: boolean;
};

export type WholeModelPlacementOptions = {
  preferredHostId?: string;
  currentHostId?: string;
  preferLocal?: boolean;
};

export type WholeModelPlacement = {
  modelId: string;
  hostId: string | null;
  hostName: string | null;
  requiredMemoryGiB: number;
  source: "preferred" | "current" | "automatic" | "unavailable";
  candidates: string[];
  reason: string;
};

export function compatibleModelHosts(
  model: WholeModelRequest,
  hosts: ModelHostCapacity[],
  options?: WholeModelPlacementOptions,
): ModelHostCapacity[];

export function planWholeModelPlacement(
  model: WholeModelRequest,
  hosts: ModelHostCapacity[],
  options?: WholeModelPlacementOptions,
): WholeModelPlacement;

export function planWholeModelPlacements(
  models: WholeModelRequest[],
  hosts: ModelHostCapacity[],
  options?: {
    preferredHosts?: Record<string, string>;
    currentHosts?: Record<string, string>;
    preferLocal?: boolean;
  },
): WholeModelPlacement[];
