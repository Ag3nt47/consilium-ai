//! Move a live Windows Wi-Fi session to an enrolled and authenticated Ethernet path.
use super::{
    direct_lan_interface, ipv6_link_local, peer_key, route_ip_allowed, Link, LinkConnection, Peer,
    SessionAdmission, CONNECT_TIMEOUT, HANDSHAKE_TIMEOUT,
};
use if_addrs::Interface;
use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::os::windows::io::AsRawSocket;
use std::time::Instant;
use tokio::io::BufReader;
use tokio::net::TcpSocket;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use windows_sys::Win32::Networking::WinSock::{
    setsockopt, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IP_UNICAST_IF,
};

fn adapter_id(interface: &Interface) -> Option<Uuid> {
    Uuid::try_parse(&interface.adapter_name).ok()
}

#[derive(Clone, Copy)]
struct WiredSource {
    address: IpAddr,
    index: u32,
}

impl WiredSource {
    fn new(interface: &Interface, enrolled: Uuid) -> Option<Self> {
        if adapter_id(interface) != Some(enrolled) || !direct_lan_interface(interface) {
            return None;
        }
        Some(Self {
            address: interface.ip(),
            index: interface.index?,
        })
    }

    fn for_endpoint(self, endpoint: SocketAddr) -> Option<(SocketAddr, SocketAddr)> {
        if self.index == 0 || self.address.is_ipv4() != endpoint.is_ipv4() {
            return None;
        }
        match (self.address, endpoint) {
            (IpAddr::V6(local), SocketAddr::V6(remote)) if ipv6_link_local(local) => {
                if !ipv6_link_local(*remote.ip()) {
                    return None;
                }
                Some((
                    SocketAddrV6::new(local, 0, 0, self.index).into(),
                    SocketAddrV6::new(*remote.ip(), remote.port(), 0, self.index).into(),
                ))
            }
            (_, SocketAddr::V6(remote)) if ipv6_link_local(*remote.ip()) => None,
            _ => Some((SocketAddr::new(self.address, 0), endpoint)),
        }
    }

    async fn connect(self, target: SocketAddr, enrolled: Uuid) -> Option<LinkConnection> {
        let (bind, target) = self.for_endpoint(target)?;
        let (socket, level, option, index) = if bind.is_ipv4() {
            (
                TcpSocket::new_v4(),
                IPPROTO_IP,
                IP_UNICAST_IF,
                self.index.to_be(),
            )
        } else {
            (
                TcpSocket::new_v6(),
                IPPROTO_IPV6,
                IPV6_UNICAST_IF,
                self.index,
            )
        };
        let socket = socket.ok()?;
        // SAFETY: the socket is live and index is a four-byte option value in the Winsock byte
        // order for this family. The setting applies only to this socket.
        if unsafe {
            setsockopt(
                socket.as_raw_socket() as usize,
                level,
                option,
                (&index as *const u32).cast(),
                4,
            )
        } != 0
        {
            return None;
        }
        socket.bind(bind).ok()?;
        let stream = timeout(CONNECT_TIMEOUT, socket.connect(target))
            .await
            .ok()?
            .ok()?;
        let address = stream.local_addr().ok()?.ip();
        let mut interfaces = if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .filter(|interface| interface.ip() == address);
        let interface = interfaces.next()?;
        if address != self.address
            || interfaces.next().is_some()
            || interface.index != Some(self.index)
            || adapter_id(&interface) != Some(enrolled)
        {
            return None;
        }
        LinkConnection::tcp(stream).ok()
    }
}

impl Link {
    pub(super) async fn try_wired_failback(&self, token: CancellationToken) {
        let Ok(Some(enrolled)) = crate::ethernet_helper::enrolled_adapter() else {
            return;
        };
        let Ok(_guard) = self.0.stress_test_lock.try_lock() else {
            return;
        };
        let Some(wireless) = crate::wifi::windows_failback_adapters(enrolled) else {
            return;
        };
        let Ok(interfaces) = if_addrs::get_if_addrs() else {
            return;
        };
        let sources: Vec<_> = interfaces
            .iter()
            .filter_map(|i| WiredSource::new(i, enrolled))
            .collect();
        if sources.is_empty() {
            return;
        }

        let peers = self.0.cfg.lock().unwrap().peers.clone();
        for peer in peers {
            let live = {
                let states = self.0.peers.lock().unwrap();
                states
                    .get(&peer.node_id)
                    .filter(|s| s.tx.is_some())
                    .and_then(|state| {
                        Some((state.generation, state.local_addr?.ip().to_canonical()))
                    })
            };
            let Some((generation, local_ip)) = live else {
                continue;
            };
            let mut matching = interfaces
                .iter()
                .filter(|interface| interface.ip().to_canonical() == local_ip);
            if !matching
                .next()
                .and_then(adapter_id)
                .is_some_and(|id| wireless.contains(&id))
                || matching.next().is_some()
            {
                continue;
            }
            tokio::select! {
                biased;
                _ = token.cancelled() => return,
                _ = self.verify_and_move(peer, generation, enrolled, &sources, token.clone()) => {}
            }
        }
    }

    async fn verify_and_move(
        &self,
        peer: Peer,
        generation: u64,
        enrolled: Uuid,
        sources: &[WiredSource],
        token: CancellationToken,
    ) {
        let Ok(key) = peer_key(&peer) else { return };
        let mut probes = JoinSet::new();
        for address in peer
            .addrs
            .iter()
            .filter_map(|address| address.parse::<SocketAddr>().ok())
            .filter(|address| route_ip_allowed(address.ip()))
            .take(12)
        {
            let Some(source) = sources
                .iter()
                .copied()
                .find(|source| source.for_endpoint(address).is_some())
            else {
                continue;
            };
            let (link, peer, key) = (self.clone(), peer.clone(), key.clone());
            probes.spawn(async move {
                let connection = source.connect(address, enrolled).await?;
                timeout(HANDSHAKE_TIMEOUT, link.probe_route(&peer, &key, connection))
                    .await
                    .ok()?
                    .ok()?;
                Some((source, address))
            });
        }

        while let Some(result) = probes.join_next().await {
            let Ok(Some((source, address))) = result else {
                continue;
            };
            let admission = SessionAdmission::WiredFailback { generation };
            if !admission.allows(self.0.peers.lock().unwrap().get(&peer.node_id))
                || crate::ethernet_helper::enrolled_adapter().ok().flatten() != Some(enrolled)
            {
                return;
            }
            let started = Instant::now();
            let Some(LinkConnection { stream, evidence }) = source.connect(address, enrolled).await
            else {
                continue;
            };
            let rtt = started.elapsed().as_millis() as u64;
            if !admission.allows(self.0.peers.lock().unwrap().get(&peer.node_id))
                || crate::ethernet_helper::enrolled_adapter().ok().flatten() != Some(enrolled)
            {
                return;
            }

            let (read, mut write) = tokio::io::split(stream);
            let mut read = BufReader::new(read);
            let Ok((reply, layer)) = self
                .authenticate_route(&peer, &key, &mut read, &mut write)
                .await
            else {
                continue;
            };

            let remote = evidence.remote_addr();
            let route = evidence.remote_endpoint();
            self.learn_addrs(&peer, &reply, remote, true);
            let link = self.clone();
            tokio::spawn(async move {
                link.session(
                    peer,
                    (key, layer),
                    read,
                    write,
                    route,
                    evidence,
                    Some(rtt),
                    token,
                    Some(admission),
                )
                .await;
            });
            return;
        }
    }
}
