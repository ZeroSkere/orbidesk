use anyhow::{anyhow, Result};
use std::net::SocketAddr;
use tokio::net::UdpSocket;

/// Parse a MAC address in `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF`, or `AABBCCDDEEFF` form.
pub fn parse_mac(input: &str) -> Result<[u8; 6]> {
    let hex_chars: String = input
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if hex_chars.len() != 12 {
        return Err(anyhow!(
            "invalid MAC address '{input}': expected 12 hex digits (e.g. AA:BB:CC:DD:EE:FF)"
        ));
    }
    let mut mac = [0u8; 6];
    for i in 0..6 {
        mac[i] = u8::from_str_radix(&hex_chars[i * 2..i * 2 + 2], 16)
            .map_err(|_| anyhow!("invalid hex byte in MAC address '{input}'"))?;
    }
    if mac == [0u8; 6] {
        return Err(anyhow!("MAC address cannot be all zeros"));
    }
    Ok(mac)
}

pub fn format_mac(mac: &[u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// Build the standard 102-byte Wake-on-LAN Magic Packet (`6 x 0xFF` + `16 x MAC`).
pub fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut pkt = [0xFFu8; 102];
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(&mac);
    }
    pkt
}

/// Broadcast a Wake-on-LAN Magic Packet to UDP ports 9 and 7.
pub async fn send_wol(mac_str: &str, broadcast_ip: Option<&str>) -> Result<String> {
    let mac = parse_mac(mac_str)?;
    let formatted = format_mac(&mac);
    let packet = build_magic_packet(mac);
    let target_ip = broadcast_ip
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("255.255.255.255");

    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    sock.set_broadcast(true)?;
    for port in [9u16, 7u16] {
        let addr: SocketAddr = format!("{target_ip}:{port}")
            .parse()
            .map_err(|_| anyhow!("invalid broadcast IP '{target_ip}'"))?;
        sock.send_to(&packet, addr).await?;
    }
    Ok(format!("Magic packet sent to {formatted} via {target_ip}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_mac_formats_and_rejects_invalid() {
        let expected = [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF];
        assert_eq!(parse_mac("AA:BB:CC:DD:EE:FF").unwrap(), expected);
        assert_eq!(parse_mac("aa-bb-cc-dd-ee-ff").unwrap(), expected);
        assert_eq!(parse_mac("aabbccddeeff").unwrap(), expected);
        assert_eq!(format_mac(&expected), "AA:BB:CC:DD:EE:FF");
        assert!(parse_mac("00:00:00:00:00:00").is_err());
        assert!(parse_mac("invalid").is_err());
    }

    #[test]
    fn builds_exact_102_byte_magic_packet() {
        let mac = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
        let pkt = build_magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        for i in 0..16 {
            let start = 6 + i * 6;
            assert_eq!(&pkt[start..start + 6], &mac);
        }
    }
}
