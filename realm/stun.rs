use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use super::crypto::fill_random_bytes;

const STUN_MAGIC_COOKIE: u32 = 0x2112_a442;
const STUN_BINDING_REQUEST: u16 = 0x0001;
const STUN_BINDING_RESPONSE: u16 = 0x0101;
const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

pub fn discover_addresses(socket: &UdpSocket, stun_servers: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let prev_timeout = socket.read_timeout().ok().flatten();
    let _ = socket.set_read_timeout(Some(Duration::from_millis(700)));

    for server in stun_servers {
        let trimmed = server.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(addrs) = trimmed.to_socket_addrs() else {
            continue;
        };
        let Some(target) = addrs.into_iter().next() else {
            continue;
        };
        if let Some(mapped) = stun_query(socket, target) {
            let s = mapped.to_string();
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }

    let _ = socket.set_read_timeout(prev_timeout);

    if let Ok(local) = socket.local_addr() {
        let ip = if local.ip().is_unspecified() {
            detect_local_ip().unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
        } else {
            local.ip()
        };
        let s = SocketAddr::new(ip, local.port()).to_string();
        if !found.contains(&s) {
            found.push(s);
        }
    }

    found
}

fn detect_local_ip() -> Option<IpAddr> {
    let probe = UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = probe.connect("8.8.8.8:80");
    probe.local_addr().ok().map(|a| a.ip())
}

fn stun_query(socket: &UdpSocket, target: SocketAddr) -> Option<SocketAddr> {
    let mut tx_id = [0u8; 12];
    fill_random_bytes(&mut tx_id);

    let mut req = [0u8; 20];
    req[0..2].copy_from_slice(&STUN_BINDING_REQUEST.to_be_bytes());
    req[2..4].copy_from_slice(&0u16.to_be_bytes());
    req[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    req[8..20].copy_from_slice(&tx_id);

    socket.send_to(&req, target).ok()?;

    let mut buf = [0u8; 512];
    for _ in 0..3 {
        let (n, _) = socket.recv_from(&mut buf).ok()?;
        if let Some(addr) = parse_binding_response(&buf[..n], &tx_id) {
            return Some(addr);
        }
    }
    None
}

pub fn parse_binding_response(packet: &[u8], expected_tx: &[u8; 12]) -> Option<SocketAddr> {
    if packet.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
    if msg_type != STUN_BINDING_RESPONSE {
        return None;
    }
    let msg_len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
    let cookie = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
    if cookie != STUN_MAGIC_COOKIE {
        return None;
    }
    if &packet[8..20] != expected_tx {
        return None;
    }
    let end = (20 + msg_len).min(packet.len());
    let mut off = 20usize;
    let mut fallback: Option<SocketAddr> = None;

    while off + 4 <= end {
        let attr_type = u16::from_be_bytes([packet[off], packet[off + 1]]);
        let attr_len = u16::from_be_bytes([packet[off + 2], packet[off + 3]]) as usize;
        off += 4;
        if off + attr_len > end {
            break;
        }
        let val = &packet[off..off + attr_len];
        if attr_type == ATTR_XOR_MAPPED_ADDRESS {
            if let Some(addr) = parse_xor_mapped(val, expected_tx) {
                return Some(addr);
            }
        } else if attr_type == ATTR_MAPPED_ADDRESS {
            if let Some(addr) = parse_mapped(val) {
                fallback = Some(addr);
            }
        }
        off += (attr_len + 3) & !3;
    }

    fallback
}

fn parse_xor_mapped(val: &[u8], tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let family = val[1];
    let xport = u16::from_be_bytes([val[2], val[3]]);
    let port = xport ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
    if family == 0x01 && val.len() >= 8 {
        let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
        let ip = Ipv4Addr::new(
            val[4] ^ cookie[0],
            val[5] ^ cookie[1],
            val[6] ^ cookie[2],
            val[7] ^ cookie[3],
        );
        return Some(SocketAddr::new(IpAddr::V4(ip), port));
    }
    if family == 0x02 && val.len() >= 20 {
        let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
        let mut ip_bytes = [0u8; 16];
        for i in 0..4 {
            ip_bytes[i] = val[4 + i] ^ cookie[i];
        }
        for i in 0..12 {
            ip_bytes[4 + i] = val[8 + i] ^ tx_id[i];
        }
        return Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip_bytes)), port));
    }
    None
}

fn parse_mapped(val: &[u8]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let family = val[1];
    let port = u16::from_be_bytes([val[2], val[3]]);
    if family == 0x01 && val.len() >= 8 {
        let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
        return Some(SocketAddr::new(IpAddr::V4(ip), port));
    }
    if family == 0x02 && val.len() >= 20 {
        let mut ip_bytes = [0u8; 16];
        ip_bytes.copy_from_slice(&val[4..20]);
        return Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip_bytes)), port));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_xor_mapped_ipv4() {
        let tx = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let mut pkt = vec![0u8; 32];
        pkt[0..2].copy_from_slice(&STUN_BINDING_RESPONSE.to_be_bytes());
        pkt[2..4].copy_from_slice(&12u16.to_be_bytes());
        pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        pkt[8..20].copy_from_slice(&tx);
        pkt[20..22].copy_from_slice(&ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
        pkt[22..24].copy_from_slice(&8u16.to_be_bytes());
        pkt[24] = 0;
        pkt[25] = 0x01;
        let xport = 45678u16 ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
        pkt[26..28].copy_from_slice(&xport.to_be_bytes());
        let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
        let ip = [203u8, 0, 113, 42];
        for i in 0..4 {
            pkt[28 + i] = ip[i] ^ cookie[i];
        }
        let parsed = parse_binding_response(&pkt, &tx).expect("valid stun response");
        assert_eq!(parsed.to_string(), "203.0.113.42:45678");
    }
}
