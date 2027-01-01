import type { api, BluetoothStatus } from "./api";

export function startBluetoothStatusPolling(
  bridge: Pick<typeof api, "bluetoothStatus" | "bluetoothSetEnabled">,
  setStatus: (status: BluetoothStatus | null) => void,
  setError: (message: string) => void,
  setBusy: (busy: boolean) => void,
) {
  let stopped = false;
  let changing = false;
  let pending: { timer: ReturnType<typeof setTimeout> } | undefined;

  function cancelRead() {
    if (pending) clearTimeout(pending.timer);
    pending = undefined;
  }

  async function refresh() {
    // Give a slow check more than one poll interval, but never wait indefinitely.
    if (stopped || changing || pending) return;
    const read = {
      timer: setTimeout(() => {
        pending = undefined;
        setError("Bluetooth status check timed out. Retrying automatically.");
      }, 10_000),
    };
    pending = read;
    try {
      const next = await bridge.bluetoothStatus();
      if (pending !== read) return;
      setStatus(next ?? null);
      setError("");
    } catch (failure) {
      if (pending === read) setError(String(failure));
    } finally {
      // An expired native call can finish while a newer read is in flight.
      if (pending === read) cancelRead();
    }
  }

  void refresh();
  const interval = setInterval(refresh, 5_000);
  return {
    async change(enabled: boolean) {
      if (stopped || changing) return;
      changing = true;
      cancelRead();
      setBusy(true);
      setError("");
      try {
        const next = await bridge.bluetoothSetEnabled(enabled);
        if (!stopped) setStatus(next);
      } catch (failure) {
        if (!stopped) setError(String(failure));
      } finally {
        changing = false;
        if (!stopped) setBusy(false);
      }
    },
    stop() {
      stopped = true;
      clearInterval(interval);
      cancelRead();
    },
  };
}
