import { useEffect, useRef, useState } from "react";
import { api, type BluetoothStatus } from "./api";
import { startBluetoothStatusPolling } from "./native-bluetooth-status";
import { OS } from "./platform";

export function NativeBluetooth({ directEnabled }: { directEnabled: boolean }) {
  const [status, setStatus] = useState<BluetoothStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const poller = useRef<ReturnType<typeof startBluetoothStatusPolling> | null>(null);

  useEffect(() => {
    const active = startBluetoothStatusPolling(api, setStatus, setError, setBusy);
    poller.current = active;
    return () => {
      poller.current = null;
      active.stop();
    };
  }, []);

  if (!status?.supported) return error ? <p className="muted small" role="alert">Could not read Bluetooth status: {error}</p> : null;
  return (
    <div className="link-card small">
      <label className="row gap-sm">
        <input type="checkbox" checked={status.enabled}
          disabled={busy || (!directEnabled && !status.enabled)}
          onChange={(event) => void poller.current?.change(event.target.checked)} />
        Native Bluetooth · Windows and Mac
      </label>
      <p className="muted">Enable this on both computers and keep the direct computer link enabled. {OS === "windows"
        ? "To pair with a linked Mac, open its card below and select Show Bluetooth code."
        : "On the linked Windows computer, open this Mac’s card and select Show Bluetooth code. Confirm the matching number in the macOS pairing prompt."}</p>
      <p role="status">{busy ? "Saving Bluetooth setting…" : status.detail}</p>
      {!directEnabled && <p className="muted">Turn on the direct computer link above to use Bluetooth.</p>}
      {error && <p role="alert">{error}</p>}
      {status.enabled && <button type="button" className="btn small ghost" disabled={busy || !directEnabled}
        onClick={() => void poller.current?.change(true)}>Restart Bluetooth</button>}
      {status.endpoint && <details><summary>Bluetooth address</summary><code>{status.endpoint}</code></details>}
    </div>
  );
}
