//! Local DNS-SD hints. A service record identifies an endpoint for pairing, never a trusted peer.

use mdns_sd::{IfKind, IfPredicate, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const SERVICE: &str = "_consilium._tcp.local.";
const BROWSE_TIME: Duration = Duration::from_millis(1_200);
const MAX_HINTS: usize = 32;

pub(super) struct Discovery {
    daemon: ServiceDaemon,
    scan: tokio::sync::Mutex<()>,
    stopped: CancellationToken,
}

impl Discovery {
    pub(super) fn publish(port: u16, ipv6: bool) -> mdns_sd::Result<Self> {
        let discovery = Self {
            daemon: ServiceDaemon::new()?,
            scan: tokio::sync::Mutex::new(()),
            stopped: CancellationToken::new(),
        };
        discovery.daemon.disable_interface(IfKind::Predicate(IfPredicate::new(move |interface| {
            !super::direct_lan_interface(interface)
                || !private_lan(interface.ip())
                || (!ipv6 && interface.ip().is_ipv6())
        })))?;
        let label = format!("consilium-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let mut service = ServiceInfo::new(SERVICE, &label, &format!("{label}.local."), "", port, None)?
            .enable_addr_auto();
        service.set_interfaces(vec![IfKind::Predicate(IfPredicate::new(move |interface| {
            super::direct_lan_interface(interface)
                && private_lan(interface.ip())
                && (ipv6 || interface.ip().is_ipv4())
        }))]);
        discovery.daemon.register(service)?;
        Ok(discovery)
    }

    pub(super) fn stop(&self) {
        if self.stopped.is_cancelled() {
            return;
        }
        self.stopped.cancel();
        let _ = self.daemon.shutdown();
    }

    pub(super) async fn browse(&self, port: u16) -> Vec<String> {
        tokio::select! {
            _ = self.stopped.cancelled() => Vec::new(),
            found = self.browse_once(port) => found,
        }
    }

    async fn browse_once(&self, port: u16) -> Vec<String> {
        let _scan = self.scan.lock().await;
        let Ok(interfaces) = if_addrs::get_if_addrs() else { return Vec::new(); };
        let Ok(events) = self.daemon.browse(SERVICE) else { return Vec::new(); };
        let browse = StopBrowse(&self.daemon);
        let deadline = tokio::time::Instant::now() + BROWSE_TIME;
        let mut hints = BTreeSet::new();
        while tokio::time::Instant::now() < deadline && hints.len() < MAX_HINTS {
            let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.recv_async()).await else { break };
            if let ServiceEvent::ServiceResolved(service) = event {
                if service.get_port() != port {
                    continue;
                }
                for address in service.get_addresses() {
                    let ip = address.to_ip_addr();
                    let scope = match address {
                        ScopedIp::V4(_) => 0,
                        ScopedIp::V6(address) => address.scope_id().index,
                        _ => continue,
                    };
                    if private_lan(ip) && !is_own_address(&interfaces, ip, scope) {
                        hints.insert((ip, scope));
                    }
                    if hints.len() >= MAX_HINTS {
                        break;
                    }
                }
            }
        }
        drop(browse);
        let candidates = hints.into_iter().flat_map(|(ip, scope)| {
            interfaces.iter()
                .filter(|interface| super::direct_lan_interface(interface))
                .filter_map(move |interface| match (ip, &interface.addr) {
                    (IpAddr::V4(ip), if_addrs::IfAddr::V4(address)) => on_link(address, ip).then(|| {
                        (SocketAddrV4::new(address.ip, 0).into(), SocketAddrV4::new(ip, port).into())
                    }),
                    (IpAddr::V6(ip), if_addrs::IfAddr::V6(address)) => {
                        ipv6_candidate(address, interface.index, ip, scope, port)
                    },
                    _ => None,
                })
        }).collect();
        super::verify_discovery_candidates(candidates).await
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Stop the daemon's query even if the frontend cancels the command mid-scan.
struct StopBrowse<'a>(&'a ServiceDaemon);

impl Drop for StopBrowse<'_> {
    fn drop(&mut self) {
        let _ = self.0.stop_browse(SERVICE);
    }
}

fn private_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => (ip.is_private() || ip.is_link_local()) && super::route_ip_allowed(ip.into()),
        IpAddr::V6(ip) => {
            (super::ipv6_link_local(ip) || (ip.segments()[0] & 0xfe00) == 0xfc00)
                && super::route_ip_allowed(ip.into())
        }
    }
}

fn is_own_address(interfaces: &[if_addrs::Interface], candidate: IpAddr, scope: u32) -> bool {
    interfaces.iter().any(|interface| {
        interface.ip() == candidate
            && (!matches!(candidate, IpAddr::V6(ip) if super::ipv6_link_local(ip))
                || scope == 0
                || interface.index == Some(scope))
    })
}

fn on_link(address: &if_addrs::Ifv4Addr, candidate: Ipv4Addr) -> bool {
    // A missing or inconsistent prefix must not be treated as /0.  Some
    // adapters expose a zero netmask while the prefix field is unavailable;
    // accepting it would make every private address look directly connected.
    if !(1..=32).contains(&address.prefixlen) {
        return false;
    }
    let local = u32::from(address.ip);
    let mask = u32::from(address.netmask);
    let expected_mask = if address.prefixlen == 32 {
        u32::MAX
    } else {
        u32::MAX << (32 - address.prefixlen)
    };
    if mask != expected_mask {
        return false;
    }
    let target = u32::from(candidate);
    private_lan(address.ip.into())
        && private_lan(candidate.into())
        && candidate != address.ip
        && target & mask == local & mask
        && (address.prefixlen >= 31 || (target != (local & mask) && target != (local | !mask)))
}

fn on_link_v6(address: &if_addrs::Ifv6Addr, candidate: Ipv6Addr) -> bool {
    if !(1..=128).contains(&address.prefixlen) || super::ipv6_link_local(address.ip) != super::ipv6_link_local(candidate) {
        return false;
    }
    let mask = u128::MAX << (128 - address.prefixlen);
    // A bit count alone cannot establish that the interface has a contiguous prefix.
    if u128::from(address.netmask) != mask {
        return false;
    }
    let local = u128::from(address.ip);
    let target = u128::from(candidate);
    private_lan(address.ip.into())
        && private_lan(candidate.into())
        && candidate != address.ip
        && target & mask == local & mask
}

fn ipv6_candidate(
    address: &if_addrs::Ifv6Addr,
    interface_index: Option<u32>,
    candidate: Ipv6Addr,
    advertised_scope: u32,
    port: u16,
) -> Option<(SocketAddr, SocketAddr)> {
    if !on_link_v6(address, candidate) {
        return None;
    }
    let link_local = super::ipv6_link_local(candidate);
    let index = interface_index.filter(|index| *index != 0);
    if (advertised_scope != 0 || link_local) && index != Some(advertised_scope) {
        return None;
    }
    let scope = if link_local { advertised_scope } else { 0 };
    Some((
        SocketAddrV6::new(address.ip, 0, 0, scope).into(),
        SocketAddrV6::new(candidate, port, 0, scope).into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_must_be_private_reachable_hosts_on_the_same_interface() {
        let interface = if_addrs::Ifv4Addr {
            ip: "192.168.4.20".parse().unwrap(),
            netmask: "255.255.255.0".parse().unwrap(),
            broadcast: Some("192.168.4.255".parse().unwrap()),
            prefixlen: 24,
        };
        assert!(on_link(&interface, "192.168.4.21".parse().unwrap()));
        for address in ["192.168.4.20", "192.168.4.0", "192.168.4.255", "192.168.5.21", "8.8.8.8", "127.0.0.1"] {
            assert!(!on_link(&interface, address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn ipv4_hints_reject_missing_or_inconsistent_prefix_metadata() {
        let base = if_addrs::Ifv4Addr {
            ip: "192.168.4.20".parse().unwrap(),
            netmask: "255.255.255.0".parse().unwrap(),
            broadcast: Some("192.168.4.255".parse().unwrap()),
            prefixlen: 24,
        };
        assert!(on_link(&base, "192.168.4.21".parse().unwrap()));

        let zero_prefix = if_addrs::Ifv4Addr { prefixlen: 0, netmask: "0.0.0.0".parse().unwrap(), ..base };
        assert!(!on_link(&zero_prefix, "192.168.4.21".parse().unwrap()));
        let mismatched = if_addrs::Ifv4Addr { netmask: "255.255.0.0".parse().unwrap(), ..base };
        assert!(!on_link(&mismatched, "192.168.4.21".parse().unwrap()));

        let point_to_point = if_addrs::Ifv4Addr {
            ip: "192.168.4.20".parse().unwrap(),
            netmask: "255.255.255.254".parse().unwrap(),
            broadcast: None,
            prefixlen: 31,
        };
        assert!(on_link(&point_to_point, "192.168.4.21".parse().unwrap()));

        let host = if_addrs::Ifv4Addr {
            ip: "192.168.4.20".parse().unwrap(),
            netmask: "255.255.255.255".parse().unwrap(),
            broadcast: None,
            prefixlen: 32,
        };
        assert!(!on_link(&host, "192.168.4.21".parse().unwrap()));
    }

    #[test]
    fn ipv6_hints_reject_noncontiguous_masks_even_with_the_right_bit_count() {
        // A Unix interface can report prefixlen as the number of set bits.
        let netmask: Ipv6Addr = "ffff:ffff:ffff:fffe::1".parse().unwrap();
        let interface = if_addrs::Ifv6Addr {
            ip: "fe80::20".parse().unwrap(),
            netmask,
            broadcast: None,
            prefixlen: u128::from(netmask).count_ones() as u8,
        };
        assert_eq!(interface.prefixlen, 64);
        assert!(ipv6_candidate(&interface, Some(7), "fe80::21".parse().unwrap(), 7, 8470).is_none());
    }

    #[test]
    fn ipv6_hints_require_a_matching_mask_and_keep_point_to_point_links() {
        let interface = if_addrs::Ifv6Addr {
            ip: "fd7a:115c::20".parse().unwrap(),
            netmask: "ffff:ffff:ffff:ffff:ffff:ffff:ffff:fffe".parse().unwrap(),
            broadcast: None,
            prefixlen: 127,
        };
        let peer = "fd7a:115c::21".parse().unwrap();
        assert!(ipv6_candidate(&interface, Some(7), peer, 0, 8470).is_some());
        for netmask in [Ipv6Addr::UNSPECIFIED, Ipv6Addr::from(u128::MAX)] {
            let mismatched = if_addrs::Ifv6Addr { netmask, ..interface };
            assert!(ipv6_candidate(&mismatched, Some(7), peer, 0, 8470).is_none(), "{netmask}");
        }
        let host = if_addrs::Ifv6Addr { prefixlen: 128, netmask: Ipv6Addr::from(u128::MAX), ..interface };
        assert!(ipv6_candidate(&host, Some(7), peer, 0, 8470).is_none());
    }

    #[test]
    fn ipv6_hints_preserve_link_local_scope_and_reject_the_wrong_interface() {
        let link_local = if_addrs::Ifv6Addr {
            ip: "fe80::20".parse().unwrap(),
            netmask: "ffff:ffff:ffff:ffff::".parse().unwrap(),
            broadcast: None,
            prefixlen: 64,
        };
        let (source, target) = ipv6_candidate(&link_local, Some(7), "fe80::21".parse().unwrap(), 7, 8470).unwrap();
        assert_eq!(source, "[fe80::20%7]:0".parse().unwrap());
        assert_eq!(target, "[fe80::21%7]:8470".parse().unwrap());
        assert!(ipv6_candidate(&link_local, Some(7), "fe80::21".parse().unwrap(), 0, 8470).is_none());
        assert!(ipv6_candidate(&link_local, Some(7), "fe80::21".parse().unwrap(), 8, 8470).is_none());

        let unique_local = if_addrs::Ifv6Addr {
            ip: "fd7a:115c::20".parse().unwrap(),
            netmask: "ffff:ffff:ffff:ffff::".parse().unwrap(),
            broadcast: None,
            prefixlen: 64,
        };
        let (source, target) = ipv6_candidate(&unique_local, Some(7), "fd7a:115c::21".parse().unwrap(), 7, 8470).unwrap();
        assert_eq!(source, "[fd7a:115c::20]:0".parse().unwrap());
        assert_eq!(target, "[fd7a:115c::21]:8470".parse().unwrap());
        assert!(ipv6_candidate(&unique_local, Some(7), "fd7a:115d::21".parse().unwrap(), 7, 8470).is_none());
        let no_prefix = if_addrs::Ifv6Addr { prefixlen: 0, ..unique_local };
        assert!(ipv6_candidate(&no_prefix, Some(7), "fd7a:115d::21".parse().unwrap(), 7, 8470).is_none());
    }
}
