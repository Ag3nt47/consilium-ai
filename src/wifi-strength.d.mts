export function wifiColor(percent: number): string;
export function wifiLabel(percent: number): string;
export function wifiDetail(status: { connected: boolean; percent: number; rssi_dbm?: number | null; link_mbps?: number | null; recovery_detail?: string } | null | undefined): string;
