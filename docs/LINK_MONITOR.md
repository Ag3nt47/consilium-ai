# Device manager and LAN console

Open **Multi-Computer Sync** from the top bar or **Settings → Connections**. Both panels appear when the direct link is enabled.

## Find a device

Open **Device manager**. Search by computer name, node ID, adapter or saved address, including addresses of offline devices. Filter for **Outbox waiting** to find packets awaiting acknowledgement. The last-seen time is the most recent contact this running app can report.

Choose **Manage** beside a device to go to its card. **Test Connection** checks authentication and reachability. **Sync Routes** requests current endpoints. **Unpair** requires confirmation and removes the shared key. If names match, check the node ID before confirming. **Pair a computer** opens the pairing section.

## Check a delay

Open **LAN console** and check which queue is growing. Outgoing packets await acknowledgement from a peer. Incoming packets await the local chat worker. An incoming delay appears when the oldest packet has waited over ten seconds. A rejected packet failed validation.

The list records changes observed between status checks, normally five seconds apart. A quick disconnect and reconnect between checks can go unseen. A changed route alone does not prove that traffic switched physical adapters. See [the physical trial](PEERLINK_PHYSICAL_TRIAL.md) for a failover test.

Filter the list by computer to follow a single connection. The totals above the list still cover all computers. The panel keeps the latest 100 changes in memory, including device names, IDs and routes. Closing the sync window or disabling the link discards its history.

**LAN notes** sends a note to one selected, connected computer that supports notes. **Refresh received notes** reads the separate inbox. A queued note still awaits delivery. **Clear all changes** clears the local history for all devices, including entries hidden by the filter. It leaves the notes inbox and delivery queues intact.
