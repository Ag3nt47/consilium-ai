import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  api,
  type NetworkDisplay,
  type NetworkDisplayHost,
  type NetworkDisplayKind,
  type NetworkDisplayMethod,
  type NetworkDisplayReach,
} from "./api";

const KINDS: { id: NetworkDisplayKind; label: string }[] = [
  { id: "tv", label: "TV" },
  { id: "monitor", label: "Monitor" },
  { id: "tablet", label: "Tablet or phone" },
  { id: "computer", label: "Another computer" },
  { id: "other", label: "Other" },
];

const METHODS: { id: NetworkDisplayMethod; label: string }[] = [
  { id: "moonlight", label: "Moonlight app (streams from Sunshine)" },
  { id: "miracast", label: "Built-in wireless display (Miracast)" },
  { id: "other", label: "Other" },
];

const label = <T extends string>(list: { id: T; label: string }[], id: T) => list.find((item) => item.id === id)?.label ?? id;

/**
 * Settings → Tools → Network displays: TVs, monitors and other screens used as extra displays for
 * this computer over Ethernet or Wi-Fi. Consilium keeps the list, checks each screen answers, and
 * says whether this computer is ready to stream to them. It never streams or installs on its own.
 */
export default function NetworkDisplays() {
  const [displays, setDisplays] = useState<NetworkDisplay[]>();
  const [host, setHost] = useState<NetworkDisplayHost>();
  const [reach, setReach] = useState<Record<string, NetworkDisplayReach | "checking">>({});
  const [error, setError] = useState("");
  const [checkingHost, setCheckingHost] = useState(false);
  const [name, setName] = useState("");
  const [kind, setKind] = useState<NetworkDisplayKind>("tv");
  const [address, setAddress] = useState("");
  const [method, setMethod] = useState<NetworkDisplayMethod>("moonlight");
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    api.networkDisplays().then(setDisplays).catch((e) => setError(String(e)));
  }, []);

  async function checkHost() {
    setCheckingHost(true);
    setError("");
    try {
      setHost(await api.networkDisplayHost());
    } catch (failure) {
      setError(String(failure));
    } finally {
      setCheckingHost(false);
    }
  }

  async function add(event: React.FormEvent) {
    event.preventDefault();
    setAdding(true);
    setError("");
    try {
      setDisplays(await api.addNetworkDisplay(name, kind, address, method));
      setName("");
      setAddress("");
    } catch (failure) {
      setError(`Couldn't add it: ${failure}`);
    } finally {
      setAdding(false);
    }
  }

  async function remove(display: NetworkDisplay) {
    setError("");
    try {
      setDisplays(await api.removeNetworkDisplay(display.id));
    } catch (failure) {
      setError(`Couldn't remove ${display.name}: ${failure}`);
    }
  }

  async function check(display: NetworkDisplay) {
    setReach((r) => ({ ...r, [display.id]: "checking" }));
    try {
      const result = await api.checkNetworkDisplay(display.id);
      setReach((r) => ({ ...r, [display.id]: result }));
    } catch (failure) {
      setReach((r) => {
        const { [display.id]: _, ...rest } = r;
        return rest;
      });
      setError(`Couldn't check ${display.name}: ${failure}`);
    }
  }

  return (
    <details className="small">
      <summary>Network displays</summary>
      <p className="muted small">
        Use a TV, monitor or tablet as an extra screen for this computer over Ethernet or Wi-Fi, without a cable. This
        computer streams with Sunshine, the screen shows it with Moonlight, and a virtual monitor makes it extend your
        desktop instead of copying it. Install Sunshine and the Virtual Display Driver from the tool list below.
      </p>
      <div className="row">
        <button type="button" className="btn small-btn" disabled={checkingHost} onClick={() => void checkHost()}>
          {checkingHost ? "Checking this computer…" : "Check this computer"}
        </button>
        {host?.sunshine_running && (
          <button
            type="button"
            className="btn ghost small-btn"
            title="Open Sunshine's page on this computer to pair a screen with its PIN"
            onClick={() => void openUrl(host.sunshine_web).catch((e) => setError(`Couldn't open Sunshine: ${e}`))}
          >
            Open Sunshine
          </button>
        )}
      </div>
      {host && (
        <div role="status">
          <p className="muted small">
            Sunshine: {host.sunshine ? (host.sunshine_running ? "running" : "installed, not running") : "not installed"}
            {" · "}Virtual monitor:{" "}
            {host.virtual_display === null ? "not checked on this computer" : host.virtual_display ? "present" : "none"}
          </p>
          {host.advice.length > 0 && (
            <ul className="muted small">
              {host.advice.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          )}
        </div>
      )}
      {displays === undefined ? (
        <p className="muted small">Loading…</p>
      ) : displays.length === 0 ? (
        <p className="muted small">No displays added yet.</p>
      ) : (
        <ul className="tool-list">
          {displays.map((display) => {
            const state = reach[display.id];
            return (
              <li key={display.id}>
                <div className="tool-head">
                  <b>{display.name}</b>
                  {state && state !== "checking" && (
                    <span className={`tool-state ${state.reachable ? "on" : ""}`} title={state.note}>
                      {state.reachable ? "Answering" : "Not answering"}
                    </span>
                  )}
                  <button
                    type="button"
                    className="btn small-btn"
                    disabled={state === "checking"}
                    title={`Check whether ${display.host} answers on the network`}
                    onClick={() => void check(display)}
                  >
                    {state === "checking" ? "Checking…" : "Check"}
                  </button>
                  <button
                    type="button"
                    className="btn ghost small-btn"
                    title={`Remove ${display.name} from the list`}
                    onClick={() => void remove(display)}
                  >
                    Remove
                  </button>
                </div>
                <div className="muted small">
                  {label(KINDS, display.kind)} · <code>{display.host}</code> · {label(METHODS, display.method)}
                </div>
                {state && state !== "checking" && <div className="muted small">{state.note}</div>}
              </li>
            );
          })}
        </ul>
      )}
      <form className="network-display-add" onSubmit={(e) => void add(e)}>
        <div className="section-label">Add a display</div>
        <label className="muted small">
          Name <input value={name} maxLength={60} placeholder="Living room TV" onChange={(e) => setName(e.target.value)} />
        </label>{" "}
        <label className="muted small">
          Kind{" "}
          <select value={kind} onChange={(e) => setKind(e.target.value as NetworkDisplayKind)}>
            {KINDS.map((k) => (
              <option key={k.id} value={k.id}>
                {k.label}
              </option>
            ))}
          </select>
        </label>{" "}
        <label className="muted small">
          Address <input value={address} placeholder="192.168.1.50" onChange={(e) => setAddress(e.target.value)} />
        </label>{" "}
        <label className="muted small">
          Connects with{" "}
          <select value={method} onChange={(e) => setMethod(e.target.value as NetworkDisplayMethod)}>
            {METHODS.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
        </label>{" "}
        <button type="submit" className="btn small-btn" disabled={adding || !name.trim() || !address.trim()}>
          {adding ? "Adding…" : "Add display"}
        </button>
      </form>
      {error && <p role="alert">{error}</p>}
    </details>
  );
}
