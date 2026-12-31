use super::EthernetStatus;
use tokio_util::sync::CancellationToken;

#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
const DISCONNECTED: EthernetStatus = EthernetStatus {
    connected: false,
    link_mbps: None,
};

/// Report the fastest known active link. An unreadable adapter only makes the result unknown
/// when no other adapter has a confirmed active link.
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
fn summarize(links: impl IntoIterator<Item = Option<EthernetStatus>>) -> Option<EthernetStatus> {
    let mut status = DISCONNECTED;
    let mut unknown = false;
    for link in links {
        match link {
            Some(link) if link.connected => {
                status.connected = true;
                if link.link_mbps > status.link_mbps {
                    status.link_mbps = link.link_mbps;
                }
            }
            None => unknown = true,
            _ => {}
        }
    }
    (status.connected || !unknown).then_some(status)
}

#[cfg(windows)]
use windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2;

#[cfg(windows)]
fn with_windows_rows<T>(inspect: impl FnOnce(&[MIB_IF_ROW2]) -> T) -> Result<T, String> {
    use std::{ptr, slice};
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_TABLE2,
    };

    struct IfTable(*mut MIB_IF_TABLE2);

    impl Drop for IfTable {
        fn drop(&mut self) {
            // SAFETY: GetIfTable2 returned this allocation; FreeMibTable releases it once.
            unsafe { FreeMibTable(self.0.cast()) };
        }
    }

    let mut raw = ptr::null_mut();
    // SAFETY: raw points to valid storage for the table pointer returned by GetIfTable2.
    if unsafe { GetIfTable2(&mut raw) } != NO_ERROR || raw.is_null() {
        return Err("Windows could not enumerate Ethernet adapters.".into());
    }
    let table = IfTable(raw);
    // SAFETY: The count describes the aligned rows that follow the header.
    let rows = unsafe {
        let count = (*table.0).NumEntries as usize;
        if count == 0 {
            return Ok(inspect(&[]));
        }
        slice::from_raw_parts(ptr::addr_of!((*table.0).Table).cast(), count)
    };
    Ok(inspect(rows))
}

#[cfg(windows)]
pub(super) fn probe() -> Option<EthernetStatus> {
    with_windows_rows(|rows| {
        summarize(
            rows.iter()
                .filter(|row| windows_is_ethernet(row))
                .map(windows_link),
        )
    })
    .ok()
    .flatten()
}

#[cfg(windows)]
fn windows_adapter_id(row: &MIB_IF_ROW2) -> uuid::Uuid {
    let guid = row.InterfaceGuid;
    uuid::Uuid::from_fields(guid.data1, guid.data2, guid.data3, &guid.data4)
}

#[cfg(windows)]
pub(super) fn windows_adapters() -> Result<Vec<crate::ethernet_helper::Adapter>, String> {
    with_windows_rows(|rows| {
        rows.iter()
            .filter(|row| windows_is_ethernet(row))
            .filter_map(|row| {
                let id = windows_adapter_id(row);
                if id.is_nil() {
                    return None;
                }
                let label = String::from_utf16_lossy(
                    row.Alias
                        .split(|&unit| unit == 0)
                        .next()
                        .unwrap_or_default(),
                );
                Some(crate::ethernet_helper::Adapter {
                    id: id.to_string(),
                    label,
                })
            })
            .collect()
    })
}

#[cfg(windows)]
fn windows_adapter(id: uuid::Uuid) -> Result<Option<MIB_IF_ROW2>, String> {
    with_windows_rows(|rows| physical_adapter(rows, id).copied())
}

#[cfg(windows)]
fn physical_adapter(rows: &[MIB_IF_ROW2], id: uuid::Uuid) -> Option<&MIB_IF_ROW2> {
    rows.iter()
        .find(|row| windows_is_ethernet(row) && windows_adapter_id(row) == id)
}

#[cfg(windows)]
pub(super) fn windows_failback_adapters(enrolled: uuid::Uuid) -> Option<Vec<uuid::Uuid>> {
    const IF_TYPE_IEEE80211: u32 = 71;
    with_windows_rows(|rows| {
        let wired = physical_adapter(rows, enrolled).and_then(windows_link)?;
        if !wired.connected {
            return None;
        }
        Some(
            rows.iter()
                .filter(|row| row.Type == IF_TYPE_IEEE80211)
                .map(windows_adapter_id)
                .filter(|id| !id.is_nil())
                .collect(),
        )
    })
    .ok()
    .flatten()
}

#[cfg(windows)]
fn windows_is_ethernet(row: &windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2) -> bool {
    use windows_sys::Win32::NetworkManagement::{
        IpHelper::IF_TYPE_ETHERNET_CSMACD,
        Ndis::{NdisPhysicalMedium802_3, NdisPhysicalMediumUnspecified},
    };

    const HARDWARE: u8 = 1 << 0;
    const FILTER: u8 = 1 << 1;
    const CONNECTOR: u8 = 1 << 2;
    const ENDPOINT: u8 = 1 << 7;
    let flags = row.InterfaceAndOperStatusFlags._bitfield;

    row.Type == IF_TYPE_ETHERNET_CSMACD
        && flags & (HARDWARE | CONNECTOR) == (HARDWARE | CONNECTOR)
        && flags & (FILTER | ENDPOINT) == 0
        && (row.PhysicalMediumType == NdisPhysicalMedium802_3
            || row.PhysicalMediumType == NdisPhysicalMediumUnspecified)
}

#[cfg(windows)]
fn windows_link(
    row: &windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2,
) -> Option<EthernetStatus> {
    use windows_sys::Win32::NetworkManagement::Ndis::{
        IfOperStatusUnknown, IfOperStatusUp, MediaConnectStateConnected,
        MediaConnectStateDisconnected,
    };

    const NOT_MEDIA_CONNECTED: u8 = 1 << 4;
    if row.MediaConnectState == MediaConnectStateDisconnected
        || row.InterfaceAndOperStatusFlags._bitfield & NOT_MEDIA_CONNECTED != 0
    {
        return Some(DISCONNECTED);
    }
    if row.OperStatus == IfOperStatusUnknown {
        return None;
    }
    if row.OperStatus != IfOperStatusUp {
        return Some(DISCONNECTED);
    }
    if row.MediaConnectState != MediaConnectStateConnected {
        return None;
    }

    let link_mbps = [row.ReceiveLinkSpeed, row.TransmitLinkSpeed]
        .into_iter()
        .find(|bps| *bps != 0 && *bps != u64::MAX)
        .map(|bps| bps as f64 / 1_000_000.0);
    Some(EthernetStatus {
        connected: true,
        link_mbps,
    })
}

#[cfg(windows)]
pub(super) fn recover(authorized: &CancellationToken) -> Result<bool, String> {
    use std::{thread, time::Duration};
    use windows_sys::Win32::NetworkManagement::Ndis::{
        NET_IF_ADMIN_STATUS_DOWN, NET_IF_ADMIN_STATUS_UP,
    };

    let Some(id) = crate::ethernet_helper::enrolled_adapter()? else {
        return Ok(false);
    };
    if windows_adapter(id)?.is_some_and(|adapter| adapter.AdminStatus != NET_IF_ADMIN_STATUS_DOWN)
        || authorized.is_cancelled()
    {
        return Ok(false);
    }
    crate::ethernet_helper::request(id, authorized)?;
    for _ in 0..60 {
        thread::sleep(Duration::from_millis(250));
        if authorized.is_cancelled() {
            let _ = crate::ethernet_helper::cancel();
            return Err(
                "Automatic Ethernet recovery was cancelled while verifying the adapter.".into(),
            );
        }
        if windows_adapter(id)
            .is_ok_and(|row| row.is_some_and(|row| row.AdminStatus == NET_IF_ADMIN_STATUS_UP))
        {
            return Ok(true);
        }
    }
    let _ = crate::ethernet_helper::cancel();
    Err("Windows did not verify that the selected Ethernet adapter was enabled.".into())
}

#[cfg(all(windows, test))]
#[test]
fn enabled_readback_and_selection_follow_guid_instead_of_first_adapter_or_index() {
    use windows_sys::core::GUID;
    use windows_sys::Win32::NetworkManagement::Ndis::NET_IF_ADMIN_STATUS_DOWN;

    let physical = |id, index| {
        let mut row = MIB_IF_ROW2 {
            InterfaceIndex: index,
            InterfaceGuid: GUID::from_u128(id),
            AdminStatus: NET_IF_ADMIN_STATUS_DOWN,
            Type: 6,
            ..Default::default()
        };
        row.InterfaceAndOperStatusFlags._bitfield = 0b101;
        row
    };
    let chosen = uuid::Uuid::from_u128(2);
    let first = physical(1, 3);
    let mut second = physical(2, 7);
    assert_eq!(
        physical_adapter(&[first, second], chosen)
            .unwrap()
            .InterfaceIndex,
        7
    );
    second.InterfaceIndex = 9;
    assert_eq!(
        physical_adapter(&[first, second], chosen)
            .unwrap()
            .InterfaceIndex,
        9
    );
    assert!(physical_adapter(&[first], chosen).is_none());
    second.InterfaceAndOperStatusFlags._bitfield = 0;
    assert!(physical_adapter(&[first, second], chosen).is_none());
}

#[cfg(target_os = "macos")]
pub(super) fn probe() -> Option<EthernetStatus> {
    // Verbose ifconfig labels the kernel interface type and includes link media and carrier.
    let output = super::run("/sbin/ifconfig", &["-a", "-v"])?;
    parse_macos_ifconfig(&output)
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_ifconfig(output: &str) -> Option<EthernetStatus> {
    /// Apple Virtualization (Docker Desktop, UTM), bridges and Apple Silicon's internal `anpi`
    /// links can report an Ethernet type without being a wired port.
    fn virtual_interface(name: &str) -> bool {
        ["vmenet", "bridge", "anpi"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
    }

    fn interface_header(line: &str) -> bool {
        !line.starts_with(char::is_whitespace)
            && line
                .split_once(':')
                .is_some_and(|(_, fields)| fields.trim_start().starts_with("flags="))
    }

    let mut lines = output.lines().peekable();
    let mut has_types = false;
    let mut links = Vec::new();
    while let Some(header) = lines.find(|line| interface_header(line)) {
        let name = header.split_once(':').map_or("", |(name, _)| name);
        let mut kind = None;
        let mut status = None;
        let mut media = None;
        while lines.peek().is_some_and(|line| !interface_header(line)) {
            let Some((key, value)) = lines.next().and_then(|line| line.trim().split_once(':'))
            else {
                continue;
            };
            match key {
                "type" => kind = Some(value.trim()),
                "status" => status = Some(value.trim()),
                "media" => media = Some(value.trim()),
                _ => {}
            }
        }
        has_types |= kind.is_some();
        if matches!(kind, Some("Ethernet" | "USB Ethernet")) && !virtual_interface(name) {
            let link = match status {
                Some("active") => Some(EthernetStatus {
                    connected: true,
                    link_mbps: media.and_then(macos_link_speed),
                }),
                Some("inactive") => Some(DISCONNECTED),
                _ => None,
            };
            links.push(link);
        }
    }
    has_types.then(|| summarize(links)).flatten()
}

#[cfg(any(target_os = "macos", test))]
fn macos_link_speed(media: &str) -> Option<f64> {
    // ifconfig shows active media in parentheses when it differs from the configured media.
    let active = media.split_once('(').map_or(media, |(_, active)| active);
    let media_type = active.split_whitespace().next()?.to_ascii_lowercase();
    let (rate, _) = media_type.split_once("base")?;
    let mbps = if let Some(gbps) = rate.strip_suffix('g') {
        gbps.parse::<f64>().ok()? * 1_000.0
    } else {
        rate.parse().ok()?
    };
    (mbps.is_finite() && mbps > 0.0).then_some(mbps)
}

#[cfg(target_os = "macos")]
pub(super) fn recover(authorized: &CancellationToken) -> Result<bool, String> {
    use std::time::Duration;

    if authorized.is_cancelled() {
        return Err("Automatic Ethernet recovery was cancelled.".into());
    }
    let order = super::run_tool(
        "/usr/sbin/networksetup",
        &["-listnetworkserviceorder"],
        Duration::from_secs(3),
        Some(authorized),
    )
    .ok_or("macOS could not list Ethernet network services.")?;
    let services = parse_macos_service_order(&order);
    let mut disabled = None;
    for service in services {
        let state = super::run_tool(
            "/usr/sbin/networksetup",
            &["-getnetworkserviceenabled", service.as_str()],
            Duration::from_secs(3),
            Some(authorized),
        )
        .and_then(|output| macos_service_enabled(&output));
        if state == Some(false) {
            disabled = Some(service);
            break;
        }
    }
    let Some(service) = disabled else {
        return Ok(false);
    };
    // Never make an automatic background task summon an administrator-password prompt. A future
    // signed helper may hold this narrow privilege; until then an elevated launch or one-time
    // human-approved setup is required.
    if unsafe { libc::geteuid() } != 0 {
        return Err(format!(
            "Automatic Ethernet recovery found the disabled macOS service {service:?}, but enabling it needs one-time administrator authorization"
        ));
    }
    if authorized.is_cancelled() {
        return Err(
            "Automatic Ethernet recovery was cancelled before changing the service.".into(),
        );
    }
    super::run_tool(
        "/usr/sbin/networksetup",
        &["-setnetworkserviceenabled", service.as_str(), "on"],
        Duration::from_secs(5),
        Some(authorized),
    )
    .ok_or_else(|| format!("macOS could not enable Ethernet service {service:?}."))?;
    for _ in 0..8 {
        if authorized.is_cancelled() {
            return Err(
                "Automatic Ethernet recovery was cancelled while verifying the service.".into(),
            );
        }
        std::thread::sleep(Duration::from_millis(250));
        let state = super::run_tool(
            "/usr/sbin/networksetup",
            &["-getnetworkserviceenabled", service.as_str()],
            Duration::from_secs(3),
            Some(authorized),
        )
        .and_then(|output| macos_service_enabled(&output));
        if state == Some(true) {
            return Ok(true);
        }
    }
    Err(format!(
        "macOS did not verify that Ethernet service {service:?} was enabled."
    ))
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_service_order(output: &str) -> Vec<String> {
    let mut service = None;
    let mut ethernet = Vec::new();
    for line in output.lines().map(str::trim) {
        if line.starts_with('(') && !line.starts_with("(Hardware Port:") {
            service = line
                .split_once(") ")
                .map(|(_, name)| name.trim_start_matches('*').trim().to_owned());
            continue;
        }
        let Some(details) = line
            .strip_prefix("(Hardware Port: ")
            .and_then(|line| line.strip_suffix(')'))
        else {
            continue;
        };
        let Some((port, device)) = details.split_once(", Device: ") else {
            continue;
        };
        let port = port.to_ascii_lowercase();
        let wired = port.contains("ethernet")
            || (port.ends_with(" lan") && !port.contains("wi-fi") && !port.contains("wireless"));
        if wired && !device.is_empty() {
            if let Some(name) = service.take().filter(|name| !name.is_empty()) {
                ethernet.push(name);
            }
        }
    }
    ethernet
}

#[cfg(any(target_os = "macos", test))]
fn macos_service_enabled(output: &str) -> Option<bool> {
    let state = output.split_whitespace().last()?;
    if state.eq_ignore_ascii_case("enabled") {
        Some(true)
    } else if state.eq_ignore_ascii_case("disabled") {
        Some(false)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
pub(super) fn probe() -> Option<EthernetStatus> {
    use std::{fs, path::Path};

    fn attribute(path: &Path, name: &str) -> Option<String> {
        fs::read_to_string(path.join(name))
            .ok()
            .map(|text| text.trim().to_owned())
    }

    let mut links = Vec::new();
    for entry in fs::read_dir("/sys/class/net").ok()? {
        // Docker and Kubernetes add and remove veth links constantly, so one interface that
        // vanishes mid-scan is skipped rather than hiding every other link's status.
        let Some(path) = entry
            .ok()
            .and_then(|entry| entry.path().canonicalize().ok())
        else {
            continue;
        };
        // Resolve class links before excluding interfaces such as bridges, veth, and VPNs.
        if !path.starts_with("/sys/devices") || path.starts_with("/sys/devices/virtual") {
            continue;
        }
        let Some(kind) = attribute(&path, "type").and_then(|kind| kind.parse::<u16>().ok()) else {
            continue;
        };
        if kind != libc::ARPHRD_ETHER
            || path.join("phy80211").exists()
            || path.join("wireless").exists()
            || attribute(&path, "uevent").is_some_and(|uevent| {
                uevent
                    .lines()
                    .any(|line| matches!(line, "DEVTYPE=wlan" | "DEVTYPE=wwan"))
            })
        {
            continue;
        }
        let carrier = attribute(&path, "carrier");
        let link = match carrier.as_deref() {
            Some("1") => Some(EthernetStatus {
                connected: true,
                link_mbps: attribute(&path, "speed")
                    .and_then(|speed| speed.parse::<u32>().ok())
                    .filter(|speed| *speed != 0 && *speed != u32::MAX)
                    .map(f64::from),
            }),
            Some("0") => Some(DISCONNECTED),
            // The kernel may decline to expose carrier when the interface is disabled.
            _ if attribute(&path, "flags")
                .and_then(|flags| u32::from_str_radix(flags.trim_start_matches("0x"), 16).ok())
                .is_some_and(|flags| flags & libc::IFF_UP as u32 == 0) =>
            {
                Some(DISCONNECTED)
            }
            _ => None,
        };
        links.push(link);
    }
    summarize(links)
}

#[cfg(target_os = "linux")]
pub(super) fn recover(_authorized: &CancellationToken) -> Result<bool, String> {
    // Linux distributions delegate adapter administration to different NetworkManager/polkit
    // policies. Do not trigger an unsolicited authorization agent from background recovery.
    Ok(false)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(super) fn probe() -> Option<EthernetStatus> {
    None
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(super) fn recover(_authorized: &CancellationToken) -> Result<bool, String> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_disconnected_unknown_and_active_links() {
        let gigabit = EthernetStatus {
            connected: true,
            link_mbps: Some(1_000.0),
        };
        let unknown_speed = EthernetStatus {
            connected: true,
            link_mbps: None,
        };
        assert_eq!(summarize([]), Some(DISCONNECTED));
        assert_eq!(summarize([Some(DISCONNECTED), None]), None);
        assert_eq!(summarize([None, Some(unknown_speed)]), Some(unknown_speed));
        assert_eq!(
            summarize([None, Some(unknown_speed), Some(gigabit), Some(DISCONNECTED)]),
            Some(gigabit)
        );
    }

    #[test]
    fn reads_apple_ethernet_type_carrier_and_active_media() {
        let output = "en0: flags=8863<UP,BROADCAST,RUNNING>\n\
            \tmedia: autoselect\n\tstatus: active\n\ttype: Wi-Fi\n\
            bridge0: flags=8863<UP,BROADCAST,RUNNING>\n\
            \tmedia: autoselect (10Gbase-T <full-duplex>)\n\tstatus: active\n\
            en3: flags=8863<UP,BROADCAST,RUNNING>\n\
            \tmedia: autoselect (2500Base-T <full-duplex>)\n\tstatus: active\n\n\ttype: USB Ethernet\n";
        assert_eq!(
            parse_macos_ifconfig(output),
            Some(EthernetStatus {
                connected: true,
                link_mbps: Some(2_500.0)
            })
        );
        assert_eq!(
            parse_macos_ifconfig(
                "en3: flags=8822\n\tmedia: 1000baseT\n\tstatus: inactive\n\ttype: Ethernet\n"
            ),
            Some(DISCONNECTED)
        );
        assert_eq!(
            parse_macos_ifconfig("en0: flags=8863\n\tstatus: active\n\ttype: Wi-Fi\n"),
            Some(DISCONNECTED)
        );
        assert_eq!(
            parse_macos_ifconfig("en3: flags=8822\n\ttype: Ethernet\n"),
            None
        );
        assert_eq!(
            parse_macos_ifconfig("en3: flags=8822\n\tstatus: active\n"),
            None
        );
        // Virtual Ethernet-typed links never count as a wired connection.
        assert_eq!(
            parse_macos_ifconfig(
                "vmenet0: flags=8863\n\tstatus: active\n\ttype: Ethernet\n\
                 anpi0: flags=8863\n\tstatus: active\n\ttype: Ethernet\n\
                 en0: flags=8863\n\tstatus: active\n\ttype: Wi-Fi\n"
            ),
            Some(DISCONNECTED)
        );
        assert_eq!(
            macos_link_speed("autoselect (10Gbase-T <full-duplex>)"),
            Some(10_000.0)
        );
        assert_eq!(macos_link_speed("autoselect (none)"), None);
    }

    #[test]
    fn reads_only_physical_ethernet_services_and_their_enabled_state() {
        let order = "An asterisk (*) denotes that a network service is disabled.\n\
            (1) *USB LAN\n(Hardware Port: USB 10/100/1000 LAN, Device: en4)\n\n\
            (2) Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n\n\
            (3) ProtonVPN\n(Hardware Port: ch.protonvpn.mac, Device: )\n";
        assert_eq!(parse_macos_service_order(order), ["USB LAN"]);
        assert_eq!(macos_service_enabled("USB LAN Enabled\n"), Some(true));
        assert_eq!(macos_service_enabled("USB LAN Disabled\n"), Some(false));
        assert_eq!(macos_service_enabled("unexpected"), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_uses_hardware_type_and_media_state() {
        use windows_sys::Win32::NetworkManagement::{
            IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2, MIB_IF_ROW2_0},
            Ndis::{
                IfOperStatusUp, MediaConnectStateConnected, MediaConnectStateDisconnected,
                MediaConnectStateUnknown, NdisPhysicalMedium802_3, NdisPhysicalMediumNative802_11,
            },
        };

        let mut row = MIB_IF_ROW2 {
            Type: IF_TYPE_ETHERNET_CSMACD,
            PhysicalMediumType: NdisPhysicalMedium802_3,
            InterfaceAndOperStatusFlags: MIB_IF_ROW2_0 {
                _bitfield: 0b0000_0101,
            },
            OperStatus: IfOperStatusUp,
            MediaConnectState: MediaConnectStateConnected,
            ReceiveLinkSpeed: 2_500_000_000,
            TransmitLinkSpeed: 1_000_000_000,
            ..Default::default()
        };
        assert!(windows_is_ethernet(&row));
        assert_eq!(
            windows_link(&row),
            Some(EthernetStatus {
                connected: true,
                link_mbps: Some(2_500.0)
            })
        );
        row.ReceiveLinkSpeed = u64::MAX;
        assert_eq!(windows_link(&row).unwrap().link_mbps, Some(1_000.0));
        row.TransmitLinkSpeed = 0;
        assert_eq!(
            windows_link(&row),
            Some(EthernetStatus {
                connected: true,
                link_mbps: None
            })
        );

        row.MediaConnectState = MediaConnectStateDisconnected;
        assert_eq!(windows_link(&row), Some(DISCONNECTED));
        row.MediaConnectState = MediaConnectStateUnknown;
        assert_eq!(windows_link(&row), None);
        for flags in [0b0000_0100, 0b0000_0111, 0b1000_0101] {
            row.InterfaceAndOperStatusFlags._bitfield = flags;
            assert!(!windows_is_ethernet(&row));
        }
        row.InterfaceAndOperStatusFlags._bitfield = 0b0000_0101;
        row.PhysicalMediumType = NdisPhysicalMediumNative802_11;
        assert!(!windows_is_ethernet(&row));
        row.PhysicalMediumType = NdisPhysicalMedium802_3;
        row.Type = IF_TYPE_IEEE80211;
        assert!(!windows_is_ethernet(&row));
    }
}
