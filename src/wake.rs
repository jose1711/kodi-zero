use crate::{
    settings::{Panel, MAC},
    Remote,
};
use gh0st_app::{Cx, Tone};
use std::net::{Ipv4Addr, UdpSocket};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mac([u8; 6]);

impl Mac {
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let mut bytes = [0; 6];
        let mut digits = raw.bytes().filter(|b| !matches!(b, b':' | b'-'));
        if !matches!(raw.len(), 12 | 17)
            || (raw.len() == 17
                && ![2, 5, 8, 11, 14]
                    .iter()
                    .all(|&i| matches!(raw.as_bytes()[i], b':' | b'-')))
        {
            return None;
        }
        for b in &mut bytes {
            let hi = (digits.next()? as char).to_digit(16)?;
            let lo = (digits.next()? as char).to_digit(16)?;
            *b = (hi * 16 + lo) as u8;
        }
        (digits.next().is_none() && bytes != [0; 6] && bytes[0] & 1 == 0).then_some(Self(bytes))
    }

    pub fn text(self) -> String {
        self.0.map(|b| format!("{b:02X}")).join(":")
    }

    fn magic(self) -> [u8; 102] {
        let mut packet = [0xff; 102];
        for chunk in packet[6..].as_chunks_mut::<6>().0 {
            chunk.copy_from_slice(&self.0);
        }
        packet
    }
}

fn arp(table: &str, ip: Ipv4Addr) -> Option<Mac> {
    table.lines().find_map(|line| {
        let mut cols = line.split_ascii_whitespace();
        if cols.next()?.parse::<Ipv4Addr>().ok()? != ip || cols.next()? != "0x1" {
            return None;
        }
        let flags = u32::from_str_radix(cols.next()?.strip_prefix("0x")?, 16).ok()?;
        if flags & 2 == 0 {
            return None;
        }
        let mac = Mac::parse(cols.next()?)?;
        cols.next()?;
        cols.next()?;
        Some(mac)
    })
}

// Linux exposes IPv4 routes in native byte order. Prefer the most specific
// direct route to the peer, otherwise the default interface's LAN.
fn broadcast(routes: &str, peer: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    let default = routes.lines().find_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let iface = fields.next()?;
        (fields.next()? == "00000000").then_some(iface)
    });
    let address = |s: &str| u32::from_str_radix(s, 16).ok().map(u32::from_be);
    routes
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let iface = fields.next()?;
            let dst = address(fields.next()?)?;
            let gateway = address(fields.next()?)?;
            let flags = u32::from_str_radix(fields.next()?, 16).ok()?;
            let mask = address(fields.nth(3)?)?;
            if iface == "lo"
                || gateway != 0
                || flags & 3 != 1
                || mask == 0
                || mask.count_ones() > 30
            {
                return None;
            }
            let matched = peer.is_some_and(|p| u32::from(p) & mask == dst);
            Some((
                (
                    matched,
                    if matched { mask.count_ones() } else { 0 },
                    Some(iface) == default,
                ),
                Ipv4Addr::from(dst | !mask),
            ))
        })
        .max_by_key(|r| r.0)
        .map(|r| r.1)
}

#[derive(Default)]
pub struct LocalTest {
    pub port: u16,
    pub arp: String,
}

impl Remote {
    /// The simulator can exercise discovery and wake without LAN traffic.
    pub fn with_loopback_wake(mut self, port: u16, arp: String) -> Self {
        self.local_test = Some(LocalTest { port, arp });
        self
    }

    pub(crate) fn learn_mac(&mut self, cx: &mut Cx) {
        let Some(std::net::IpAddr::V4(ip)) = self.client.http_peer().map(|peer| peer.addr.ip())
        else {
            return;
        };
        self.client.last_ip = Some(ip);
        let index = self.config.active;
        let Some(k) = self.config.instances.get_mut(index) else {
            return;
        };
        if k.mac.is_some() {
            return;
        }
        let table = match &self.local_test {
            Some(test) => test.arp.clone(),
            None => std::fs::read_to_string("/proc/net/arp").unwrap_or_default(),
        };
        let Some(mac) = arp(&table, ip) else { return };
        k.mac = Some(mac);
        if let Panel::Edit(form) = &mut self.panel {
            if form.index == index && form.fields[MAC].text().is_empty() {
                form.fields[MAC].set(&mac.text());
            }
        }
        if !self
            .file
            .as_ref()
            .is_some_and(|p| self.config.save(p).is_ok())
        {
            cx.toast_tone(Tone::Warning, "Could not save wake settings");
        }
    }

    fn send_wake(&self, mac: Mac) -> std::io::Result<()> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        let packet = mac.magic();
        if let Some(test) = &self.local_test {
            return socket
                .send_to(&packet, (Ipv4Addr::LOCALHOST, test.port))
                .map(|_| ());
        }
        socket.set_broadcast(true)?;
        let peer = self
            .client
            .last_ip
            .or_else(|| self.config.current()?.host.parse().ok());
        let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        let directed = broadcast(&routes, peer)
            .filter(|ip| *ip != Ipv4Addr::BROADCAST)
            .map(|ip| socket.send_to(&packet, (ip, 9)));
        let limited = socket.send_to(&packet, (Ipv4Addr::BROADCAST, 9));
        if directed.is_some_and(|s| s.is_ok()) {
            Ok(())
        } else {
            limited.map(|_| ())
        }
    }

    pub(crate) fn wake(&mut self, cx: &mut Cx) {
        if self.client.state.online {
            cx.toast("Kodi is already online");
            return;
        }
        if self.client.waking() {
            cx.toast("Waiting for Kodi");
            return;
        }
        let Some(mac) = self.config.current().and_then(|k| k.mac) else {
            cx.toast("No MAC address. Set it in P or connect once");
            return;
        };
        if self.send_wake(mac).is_err() {
            cx.toast_tone(Tone::Warning, "Could not send wake packet");
            return;
        }
        self.panel = Panel::Remote;
        self.client.begin_wake(&self.config, cx);
        cx.toast("Wake sent. Waiting for Kodi");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arp_requires_matching_complete_ethernet_record() {
        let ip = Ipv4Addr::LOCALHOST;
        let address = "02:00:00:11:22:33";
        let record = format!("{ip} 0x1 0x2 {address} * test");
        assert_eq!(arp(&record, ip), Mac::parse(address));
        assert!(arp(&record, Ipv4Addr::UNSPECIFIED).is_none());
        for table in [
            "",
            "incomplete",
            &record.replace("0x2", "0x0"),
            &record.replace("0x1", "0x6"),
            &record.replace(address, "00:00:00:00:00:00"),
        ] {
            assert!(arp(table, ip).is_none());
        }
    }

    #[test]
    fn direct_interface_broadcast_uses_longest_matching_route() {
        let table="test0 00000000 010200C0 0003 0 0 0 00000000\ntest0 000200C0 00000000 0001 0 0 0 00FFFFFF\ntest1 000200C0 00000000 0001 0 0 0 80FFFFFF";
        assert_eq!(broadcast(table, None), Some(Ipv4Addr::new(192, 0, 2, 255)));
        assert_eq!(
            broadcast(table, Some(Ipv4Addr::new(192, 0, 2, 35))),
            Some(Ipv4Addr::new(192, 0, 2, 127))
        );
        assert_eq!(broadcast("", None), None);
    }

    #[test]
    fn mac_formats_and_magic_bytes() {
        let mac = Mac::parse("020000aabbcc").unwrap();
        assert_eq!(mac.text(), "02:00:00:AA:BB:CC");
        assert_eq!(Mac::parse("02-00-00-aa-bb-cc"), Some(mac));
        for s in [
            "000000000000",
            "FFFFFFFFFFFF",
            "010000000001",
            "z20000000011",
            "1234",
            "é:bb:cc:dd:ee:ff",
        ] {
            assert!(Mac::parse(s).is_none());
        }
        let mut bytes = vec![255; 6];
        bytes.extend([2, 0, 0, 170, 187, 204].repeat(16));
        assert_eq!(mac.magic().as_slice(), bytes);
    }
}
