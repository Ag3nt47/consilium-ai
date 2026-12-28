# Proton VPN and the local Consilium mesh

Consilium keeps Proton VPN enabled and does not weaken its kill switch. PeerLink mDNS and subnet
discovery exclude tunnel interfaces by identity. Route advertising excludes adapters explicitly
named Proton/PVPN, while preserving unnamed private tunnels and Tailscale/CGNAT routes. An address
in `10/8` is not, by itself, treated as a VPN.

Proton VPN's supported fix is **Allow LAN connections**:

- Windows: **Settings → Connection → Advanced settings → Allow LAN connections**, then Apply or
  Reconnect.
- macOS: **Settings → Connection → Allow LAN connections**, then reconnect when prompted.

Proton documents that its kill switch can block local-network devices. Do not work around that
policy with a broad firewall exception or default-route change. If the chosen threat model needs
the kill switch, keep it on and use Proton's LAN control; if policy intentionally forbids LAN
traffic, PeerLink should remain offline.

Official references:

- <https://protonvpn.com/support/lan-connections>
- <https://protonvpn.com/support/what-is-kill-switch>
- <https://protonvpn.com/support/local-dns-devices-by-name>

## Automatic Ethernet recovery on Windows

The normal desktop process is not an administrator and cannot enable an administratively disabled
network adapter. In **System Status → Ethernet**, choose **Allow automatic recovery once** to open
Windows' ordinary UAC prompt. Consilium then copies the exact running build into a protected
Program Files folder and registers one fixed, on-demand Scheduled Task for the current Windows
account. The task accepts no command, path, adapter name, or network target; it can only enable one
physical Ethernet adapter that Windows reports as administratively disabled, then verify the state.

Consilium invokes that task only while a saved computer is offline. Pilot assignment, Wi-Fi and
Bluetooth recovery, route dialing, and the authenticated PeerLink handshake remain in the ordinary
desktop process. An adapter becoming enabled is not treated as a successful recovery until the
normal encrypted peer handshake completes. **Remove automatic recovery** deletes the task and the
protected helper copy through the same visible UAC path. Stopping Consilium's recovery cancels its
wait and ends an in-flight helper task.

If the helper has not been allowed, or Windows removes or refuses it, recovery fails closed and
System Status shows the reason. Automatic recovery never changes Proton VPN settings, firewall
policy, DNS, the default route, or kill-switch policy.

## Bounded diagnostic and repair scripts

The scripts refuse public peer addresses and never change Proton settings, DNS, the default route,
or kill-switch state. `fix` adds only a temporary `/32` host route to a physical adapter. Windows
also adds one named inbound TCP 8470 rule on that adapter's Private firewall profile. The scripts
record the exact objects before changing them. If the repair is interrupted or cleanup fails, the
record remains available for `undo`. Once the recorded objects are absent, `undo` clears the record.

Windows PowerShell:

```powershell
.\scripts\consilium-mesh-vpn.ps1 check 192.168.1.40
# After enabling Allow LAN connections, if check still selects the tunnel:
Start-Process powershell -Verb RunAs -ArgumentList '-NoProfile','-File','.\scripts\consilium-mesh-vpn.ps1','fix','192.168.1.40'
Start-Process powershell -Verb RunAs -ArgumentList '-NoProfile','-File','.\scripts\consilium-mesh-vpn.ps1','undo'
```

macOS:

```sh
./scripts/consilium-mesh-vpn.sh check 192.168.1.40
# After enabling Allow LAN connections, if check still selects utun:
sudo ./scripts/consilium-mesh-vpn.sh fix 192.168.1.40
sudo ./scripts/consilium-mesh-vpn.sh undo
```

Elevation is never automatic. In a Consilium conversation the exact `fix` or `undo` command still
needs a human-only elevated-command approval before it is run.
