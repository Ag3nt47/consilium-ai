import type { MeshRadioCapabilities, RadioCapability, RadioPowerState, RecoveryOutcome, RecoverySupport } from "./api";

export function formatRadioPower(state: RadioPowerState): string;
export function formatRecoverySupport(support: RecoverySupport): string;
export function formatRecoveryOutcome(outcome: RecoveryOutcome): string;
export function formatRadioLine(label: string, capability: RadioCapability | null | undefined): string;
export function summarizeMeshCapabilities(capabilities: MeshRadioCapabilities | null | undefined): string;
