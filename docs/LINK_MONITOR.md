# Device Manager and LAN Console

Open **Multi-Computer Sync** from the top bar or **Settings → Connections**. With the direct link enabled, switch between **Device Manager**, **LAN Console**, and **Pair & settings**. The totals always cover every paired computer.

## Find or pair a computer

In **Device Manager**, search by computer name, node ID, adapter, active route or saved address. Saved addresses remain searchable when a computer is offline. Choose **With queued packets** to find devices awaiting acknowledgement. If several cards match, **Jump to a computer** takes you straight to a card. Filters preserve test results and unfinished route entries.

**Test Connection** checks authentication and reachability. **Sync Routes** requests current endpoints. The last-seen time reflects the most recent contact this running app can report. A device card shows the latest rejection reason and clock offset when available. **Unpair** removes the shared key after confirmation. Check the full node ID in the confirmation, especially when names match.

**Pair another computer** opens the pairing instructions in **Pair & settings**. Opening a discovered address goes directly to the join form.

If an IPv6 address is missing from automatic discovery, check the local adapter’s network settings.
Consilium skips an mDNS hint when the adapter’s netmask is missing, has gaps or disagrees with its
prefix length. A link-local hint also needs the matching interface scope. You can still enter a
known address manually.

The [discovery tests](../src-tauri/src/link_discovery.rs) use synthetic interfaces. Both new
checks reproduced incorrect acceptance before the fix. All five address-selection tests passed
in isolation after it, including a valid `/127` point-to-point link and a `/128` host with no
peer. Live discovery between two computers still needs verification.

## Check a delay

In **LAN Console**, outgoing packets await acknowledgement from a peer. Incoming packets await the local chat worker. An incoming delay appears when the oldest packet has waited over ten seconds. A rejected packet failed validation.

**Recent changes** records differences between status checks, normally five seconds apart. A quick disconnect and reconnect between checks can go unseen. Filter by computer to follow a single connection. Removed computers remain selectable while their entries are in the log.

The panel keeps the latest 100 changes in memory, including names, IDs, routes and packet counts. Closing the panel or disabling the link discards its history. **Clear all changes** clears the history for every computer, including hidden entries. It leaves the notes inbox and delivery queues intact.

A changed route alone cannot confirm that traffic switched physical adapters. **Route diagnostics** includes a communication stress test that switches the live connection between routes and posts results in chat. See [the physical trial](PEERLINK_PHYSICAL_TRIAL.md) for a failover test.

## Send a LAN note

Choose **Write a note** on a connected computer that supports notes, or select a recipient in **LAN Console**. Drafts stay separate for each recipient while the panel remains open. A disconnect disables sending until that computer reconnects. A queued note still awaits delivery.

Notes stay outside council conversations. The inbox refreshes when you open **LAN Console** and every ten seconds while it is active. Use **Refresh received notes** for an immediate check.
