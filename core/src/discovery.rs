//! Small UDP beacons with no account or file information.
use anyhow::Result;
use if_addrs::IfAddr;
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

pub const PORT: u16 = 42836;
pub fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}
fn interfaces() -> Vec<if_addrs::Ifv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| match iface.addr {
            IfAddr::V4(addr) if local(addr.ip) => Some(addr),
            _ => None,
        })
        .collect()
}
pub fn addresses() -> Vec<Ipv4Addr> {
    interfaces().into_iter().map(|i| i.ip).collect()
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub ip: Ipv4Addr,
    pub mobile: bool,
    pub id: String,
}

pub fn discover(id: &str, mut update: impl FnMut(Vec<Peer>) -> bool) -> Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))?;
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut peers = BTreeMap::new();
    let mut payload = [0; 40];
    payload[..8].copy_from_slice(b"CERCA2?D");
    if cfg!(target_os = "android") {
        payload[7] = b'M';
    }
    payload[8..].copy_from_slice(id.as_bytes());
    let mut response = payload;
    response[6] = b'!';
    let mut next = Instant::now();
    let mut own = Vec::new();
    let mut buf = [0; 64];
    loop {
        let now = Instant::now();
        if now >= next {
            let nics = interfaces();
            own = nics.iter().map(|nic| nic.ip).collect();
            for addr in nics
                .iter()
                .map(|nic| nic.broadcast.unwrap_or(Ipv4Addr::BROADCAST))
            {
                let _ = socket.send_to(&payload, (addr, PORT));
            }
            peers.retain(|_, (_, seen)| now.duration_since(*seen) < Duration::from_secs(9));
            if !update(
                peers
                    .values()
                    .map(|(peer, _): &(Peer, Instant)| peer.clone())
                    .collect(),
            ) {
                break;
            }
            next = now + Duration::from_secs(2);
        }
        match socket.recv_from(&mut buf) {
            Ok((40, SocketAddr::V4(addr)))
                if addr.port() == PORT
                    && local(*addr.ip())
                    && !own.contains(addr.ip())
                    && &buf[..6] == b"CERCA2"
                    && matches!(buf[6], b'?' | b'!')
                    && matches!(buf[7], b'D' | b'M') =>
            {
                let ip = *addr.ip();
                if peers.len() >= 64 && !peers.contains_key(&ip) {
                    continue;
                }
                let peer = Peer {
                    ip,
                    mobile: buf[7] == b'M',
                    id: String::from_utf8_lossy(&buf[8..40]).into_owned(),
                };
                if buf[6] == b'?' {
                    let _ = socket.send_to(&response, addr);
                }
                peers.insert(ip, (peer, Instant::now()));
            }
            Err(e)
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Err(e.into())
            }
            _ => {}
        }
    }
    Ok(())
}
