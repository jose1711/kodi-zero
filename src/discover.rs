//! Finds Kodi on the local network. Kodi announces its remote control ports
//! over multicast DNS, so one question is enough and no address is probed.
use crate::{
    config::{Config, HTTP_PORT},
    settings::Panel,
    Remote,
};
use gh0st_app::prelude::*;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::AsRawFd;

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
const TCP: &str = "_xbmc-jsonrpc";
const WEB: &str = "_xbmc-jsonrpc-h";
const LIMIT: usize = 32;
// Anybody on the network may answer, and the keys wait meanwhile. One Kodi
// needs seven records.
const RECORDS: usize = 64;
const PACKETS: usize = 8;
const PTR: u16 = 12;
const SRV: u16 = 33;
const A: u16 = 1;

/// One announced service of one Kodi.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub ip: Ipv4Addr,
    pub port: u16,
    // The host name behind the service, to spot a Kodi saved by its name.
    target: String,
    // The port was in the answer. Otherwise it is only the usual one.
    sure: bool,
    web: bool,
}

impl Found {
    fn same_kodi(&self, other: &Self) -> bool {
        self.name == other.name && self.ip == other.ip
    }

    /// Saved under the very same address.
    fn saved(&self, cfg: &Config) -> bool {
        let same = |host: &str| host.parse::<IpAddr>().is_ok_and(|ip| ip == self.ip);
        cfg.instances
            .iter()
            .any(|k| k.port == self.port && same(&k.host))
    }

    /// Saved by a host name that looks the same. The rest of the name may
    /// still make it another machine.
    fn named(&self, cfg: &Config) -> bool {
        let short = |host: &str| host.split('.').next().unwrap_or("").to_ascii_lowercase();
        !self.target.is_empty()
            && cfg.instances.iter().any(|k| {
                k.port == self.port
                    && k.host.parse::<IpAddr>().is_err()
                    && short(&k.host) == short(&self.target)
            })
    }
}

fn question() -> Vec<u8> {
    // Not from port 5353, so the answer comes back to this socket alone.
    let mut q = vec![0x4b, 0x5a, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
    for service in [TCP, WEB] {
        for label in [service, "_tcp", "local"] {
            q.push(label.len() as u8);
            q.extend(label.as_bytes());
        }
        q.extend([0, 0, PTR as u8, 0, 1]);
    }
    q
}

fn number(p: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*p.get(at)?, *p.get(at + 1)?]))
}

/// The labels of a name and the position after it.
fn labels(p: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let mut found = Vec::new();
    let mut end = None;
    // The longest name in DNS. It also ends a loop of labels and pointers.
    let mut size = 0;
    for _ in 0..255 {
        let len = *p.get(at)? as usize;
        match len {
            0 => return Some((found, end.unwrap_or(at + 1))),
            1..=63 => {
                size += 1 + len;
                if size > 254 {
                    return None;
                }
                let raw = p.get(at + 1..at + 1 + len)?;
                found.push(String::from_utf8_lossy(raw).into_owned());
                at += 1 + len;
            }
            192..=255 => {
                end.get_or_insert(at + 2);
                at = (number(p, at)? & 0x3fff) as usize;
            }
            _ => return None,
        }
    }
    None
}

fn same(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Kodi calls itself "Kodi (host)" until it gets a name of its own.
fn title(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).take(64).collect();
    let clean = clean.trim();
    let host = clean
        .strip_prefix("Kodi (")
        .and_then(|s| s.strip_suffix(')'))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    host.unwrap_or(clean).into()
}

fn parse(p: &[u8], from: Ipv4Addr) -> Option<Vec<Found>> {
    // Only a complete answer without an error.
    if number(p, 2)? & 0x800f != 0x8000 {
        return None;
    }
    let mut at = 12;
    let questions = number(p, 4)? as usize;
    if questions > RECORDS {
        return None;
    }
    for _ in 0..questions {
        at = labels(p, at)?.1 + 4;
    }
    let records = [6, 8, 10]
        .iter()
        .map(|&i| number(p, i).map(usize::from))
        .sum::<Option<usize>>()?;
    let (mut names, mut ports, mut addresses) = (vec![], vec![], vec![]);
    for _ in 0..records.min(RECORDS) {
        let (owner, next) = labels(p, at)?;
        let kind = number(p, next)?;
        let data = next + 10;
        at = data + number(p, next + 8)? as usize;
        let raw = p.get(data..at)?;
        match kind {
            PTR => names.push((owner, labels(p, data)?.0)),
            SRV => ports.push((owner, number(p, data + 4)?, labels(p, data + 6)?.0)),
            A => addresses.push((owner, Ipv4Addr::from(<[u8; 4]>::try_from(raw).ok()?))),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for (owner, instance) in names {
        let web = match owner.first() {
            Some(s) if s.eq_ignore_ascii_case(TCP) => false,
            Some(s) if s.eq_ignore_ascii_case(WEB) => true,
            _ => continue,
        };
        let Some(name) = instance.first().filter(|_| instance.len() > owner.len()) else {
            continue;
        };
        let service = ports.iter().find(|s| same(&s.0, &instance));
        let default = if web {
            HTTP_PORT
        } else {
            crate::config::DEFAULT_PORT
        };
        let port = service.map_or(default, |s| s.1);
        if port == 0 {
            continue;
        }
        // The sender is reachable for sure, its other interfaces may not be.
        let mut own = addresses
            .iter()
            .filter(|a| service.is_some_and(|s| same(&a.0, &s.2)))
            .map(|a| a.1)
            .filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast())
            .peekable();
        let first = own.peek().copied();
        let ip = first.filter(|_| !own.any(|ip| ip == from)).unwrap_or(from);
        found.push(Found {
            name: title(name),
            ip,
            port,
            target: service
                .and_then(|s| s.2.first().cloned())
                .unwrap_or_default(),
            sure: service.is_some(),
            web,
        });
    }
    Some(found)
}

#[derive(Default)]
pub struct Discover {
    pub list: List,
    // The user chose a row, so a new one must not take the selection.
    moved: bool,
    found: Vec<Found>,
    web: Vec<Found>,
    socket: Option<(UdpSocket, Watch)>,
    timer: Option<Timer>,
    sent: u32,
    // A simulator asks this loopback port instead, or nobody at port 0.
    pub test: Option<u16>,
}

impl Discover {
    pub fn stop(&mut self, cx: &mut Cx) {
        if let Some((_, watch)) = self.socket.take() {
            cx.unwatch(watch);
        }
        if let Some(t) = self.timer.take() {
            cx.cancel(t);
        }
    }

    fn run(&mut self, cx: &mut Cx) {
        self.stop(cx);
        self.sent = 0;
        self.list.set_len(self.found.len() + 1);
        if let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) {
            if socket.set_nonblocking(true).is_ok() {
                let watch = cx.watch(socket.as_raw_fd());
                self.socket = Some((socket, watch));
            }
        }
        self.ask(cx);
    }

    // Wi-Fi drops multicast easily, and Kodi may be only starting. The search
    // therefore goes on slowly for as long as the list is open.
    fn ask(&mut self, cx: &mut Cx) {
        if let Some((socket, _)) = &self.socket {
            let to = match self.test {
                Some(port) => (Ipv4Addr::LOCALHOST, port),
                None => GROUP,
            };
            if to.1 != 0 {
                // Without a network the next attempt may do better.
                let _ = socket.send_to(&question(), to);
            }
        }
        self.sent += 1;
        self.timer = Some(cx.after(match self.sent {
            1 => 1000,
            2 => 2000,
            _ => 10_000,
        }));
    }

    pub fn timer(&mut self, t: Timer, cx: &mut Cx) -> bool {
        if self.timer != Some(t) {
            return false;
        }
        self.ask(cx);
        cx.redraw();
        true
    }

    pub fn ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let Some((socket, _)) = self.socket.as_ref().filter(|s| s.1 == w) else {
            return false;
        };
        let mut packet = [0; 9000];
        let mut news = Vec::new();
        // Bounded, so that a flood cannot hold the keys.
        for _ in 0..PACKETS {
            let Ok((len, SocketAddr::V4(from))) = socket.recv_from(&mut packet) else {
                break;
            };
            news.extend(parse(&packet[..len], *from.ip()).unwrap_or_default());
        }
        for item in news {
            self.add(item);
        }
        cx.redraw();
        true
    }

    fn add(&mut self, item: Found) {
        let list = if item.web {
            &mut self.web
        } else {
            &mut self.found
        };
        if let Some(old) = list.iter_mut().find(|old| old.same_kodi(&item)) {
            if item.sure || !old.sure {
                *old = item;
            }
            return;
        }
        if list.len() == LIMIT {
            return;
        }
        let web = item.web;
        list.push(item);
        if web {
            return;
        }
        // The new row is the last one before the manual entry.
        let manual = self.found.len() - 1;
        let chosen = self.list.selected();
        self.list.set_len(self.found.len() + 1);
        if !self.moved {
            self.list.select(0);
        } else if chosen == manual {
            self.list.select(manual + 1);
        }
    }

    pub fn draw(&self, cfg: &Config, ui: &mut Ui) {
        ui.note(match (self.found.is_empty(), self.sent) {
            (false, _) => "Kodi on this network",
            (true, 0..=2) => "Searching the network…",
            _ => "None yet. Is Zeroconf on in Kodi?",
        });
        let values: Vec<_> = self
            .found
            .iter()
            .map(|f| {
                if f.saved(cfg) || f.named(cfg) {
                    "Added".into()
                } else {
                    f.ip.to_string()
                }
            })
            .collect();
        let rows: Vec<_> = self
            .found
            .iter()
            .zip(&values)
            .map(|(f, value)| Row::link(&f.name).value(value))
            .chain([Row::link("Enter address")])
            .collect();
        ui.list(&self.list, &rows);
    }
}

impl Remote {
    /// Stand in for the network in a simulator run.
    pub fn with_discovery(mut self, port: u16) -> Self {
        self.discover.test = Some(port);
        self
    }

    pub(crate) fn find(&mut self, cx: &mut Cx) {
        self.discover.found.clear();
        self.discover.web.clear();
        self.discover.moved = false;
        self.find_again(cx);
    }

    /// Goes on with the rows found before.
    pub(crate) fn find_again(&mut self, cx: &mut Cx) {
        self.discover.run(cx);
        self.panel = Panel::Found;
    }

    pub(crate) fn found_key(&mut self, key: Key, cx: &mut Cx) {
        self.discover.moved = true;
        let Some(i) = crate::list_key(&mut self.discover.list, key) else {
            return;
        };
        cx.reset_interaction();
        let found = self.discover.found.get(i).cloned();
        if found.as_ref().is_some_and(|f| f.saved(&self.config)) {
            cx.toast("This Kodi is already in your list");
            return;
        }
        let http = found.as_ref().and_then(|f| {
            let web = self.discover.web.iter().find(|w| w.same_kodi(f))?;
            Some(web.port)
        });
        self.discover.stop(cx);
        self.panel = crate::settings::Editor::add(&self.config, found, http.unwrap_or(HTTP_PORT));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENDER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

    fn name(labels: &[&str]) -> Vec<u8> {
        let mut out = vec![];
        for l in labels {
            out.push(l.len() as u8);
            out.extend(l.as_bytes());
        }
        out.push(0);
        out
    }

    fn record(owner: &[u8], kind: u16, data: &[u8]) -> Vec<u8> {
        let mut out = owner.to_vec();
        out.extend(kind.to_be_bytes());
        // Cache flush bit, class IN, TTL.
        out.extend([0x80, 1, 0, 0, 0, 10]);
        out.extend((data.len() as u16).to_be_bytes());
        out.extend(data);
        out
    }

    fn packet(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0, 0, 0x84, 0, 0, 0, 0, records.len() as u8, 0, 0, 0, 0];
        out.extend(records.concat());
        out
    }

    fn service(kind: &str, instance: &str, port: u16) -> Vec<Vec<u8>> {
        let full = name(&[instance, kind, "_tcp", "local"]);
        let mut data = vec![0, 0, 0, 0];
        data.extend(port.to_be_bytes());
        data.extend(name(&["box", "local"]));
        vec![
            record(&name(&[kind, "_tcp", "local"]), PTR, &full),
            record(&full, SRV, &data),
        ]
    }

    #[test]
    fn both_ports_come_from_one_packet_with_compressed_names() {
        // The layout of a real answer: question, PTR, SRV and A with pointers.
        let mut p = vec![0x4b, 0x5a, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 2];
        p.extend(name(&[TCP, "_tcp", "local"]));
        p.extend([0, 12, 0, 1]);
        let local = 12 + 1 + TCP.len() as u8 + 5;
        let instance = p.len() as u8 + 12;
        let mut label = vec![14];
        label.extend(b"Kodi (bedroom)");
        label.extend([0xc0, 12]);
        p.extend(record(&[0xc0, 12], PTR, &label));
        let host = p.len() as u8 + 12 + 6;
        let mut srv = vec![0, 0, 0, 0, 0x23, 0x83, 3];
        srv.extend(b"box");
        srv.extend([0xc0, local]);
        p.extend(record(&[0xc0, instance], SRV, &srv));
        p.extend(record(&[0xc0, host], A, &SENDER.octets()));
        let found = parse(&p, SENDER).unwrap();
        assert_eq!(
            found,
            [Found {
                name: "bedroom".into(),
                ip: SENDER,
                port: 9091,
                target: "box".into(),
                sure: true,
                web: false
            }]
        );
        // Every cut and every wrong byte ends quietly.
        for i in 0..p.len() {
            parse(&p[..i], SENDER);
            for b in [0, 1, 63, 64, 192, 255] {
                let mut bad = p.clone();
                bad[i] = b;
                parse(&bad, SENDER);
            }
        }
    }

    #[test]
    fn the_sender_is_preferred_and_unusable_addresses_are_not_offered() {
        let at = |addresses: &[[u8; 4]]| {
            let mut records = service(TCP, "TV", 9090);
            let host = name(&["BOX", "local"]);
            records.extend(addresses.iter().map(|a| record(&host, A, a)));
            parse(&packet(&records), SENDER).unwrap()[0].ip
        };
        assert_eq!(at(&[]), SENDER);
        assert_eq!(at(&[[172, 17, 0, 1], SENDER.octets()]), SENDER);
        assert_eq!(at(&[[127, 0, 0, 1], [0, 0, 0, 0]]), SENDER);
        // A reflector passes on the answer of another network.
        assert_eq!(at(&[[198, 51, 100, 9]]), Ipv4Addr::new(198, 51, 100, 9));
    }

    #[test]
    fn questions_errors_and_other_services_are_ignored() {
        let mut p = packet(&service(TCP, "TV", 9090));
        assert_eq!(parse(&p, SENDER).unwrap().len(), 1);
        p[2] = 0;
        assert_eq!(parse(&p, SENDER), None);
        p[2] = 0x84;
        p[3] = 3;
        assert_eq!(parse(&p, SENDER), None);
        for records in [service("_http", "TV", 80), service(TCP, "TV", 0)] {
            assert_eq!(parse(&packet(&records), SENDER), Some(vec![]));
        }
        assert_eq!(parse(&question(), SENDER), None);
        // Two pointers at each other.
        let mut p = packet(&[]);
        p[7] = 1;
        p.extend([0xc0, 14, 0xc0, 12]);
        assert_eq!(parse(&p, SENDER), None);
    }

    #[test]
    fn a_missing_service_record_means_the_default_port() {
        let ports = [TCP, WEB].map(|kind| {
            let records = &service(kind, "TV", 1)[..1];
            parse(&packet(records), SENDER).unwrap()[0].port
        });
        assert_eq!(ports, [9090, 8080]);
    }

    #[test]
    fn default_names_lose_their_wrapping() {
        for (raw, shown) in [
            ("Kodi (elf)", "elf"),
            ("Kodi ()", "Kodi ()"),
            ("Kodi", "Kodi"),
            (" Obývačka\n", "Obývačka"),
            ("Kodi (elf) #2", "Kodi (elf) #2"),
        ] {
            assert_eq!(title(raw), shown);
        }
    }

    #[test]
    fn a_saved_kodi_is_known_by_address_or_by_name() {
        let found = parse(&packet(&service(TCP, "TV", 9090)), SENDER).unwrap();
        for (host, port, saved, named) in [
            ("192.0.2.7", "9090", true, false),
            ("192.0.2.7", "9091", false, false),
            ("192.0.2.70", "9090", false, false),
            ("box", "9090", false, true),
            ("Box.lan", "9090", false, true),
            ("box", "9091", false, false),
            ("other", "9090", false, false),
        ] {
            let cfg = Config::parse(host, port, "10").unwrap();
            let got = (found[0].saved(&cfg), found[0].named(&cfg));
            assert_eq!(got, (saved, named), "{host}:{port}");
        }
    }

    #[test]
    fn a_hostile_answer_costs_little() {
        // Names of many short labels are slow to compare.
        let named = |n: usize| {
            let full = name(&vec!["a"; n]);
            parse(&packet(&[record(&full, A, &SENDER.octets())]), SENDER)
        };
        assert!(named(127).is_some());
        assert!(named(128).is_none());
        // So are many records.
        let one = service(TCP, "TV", 9090);
        let many: Vec<_> = (0..100).flat_map(|_| one.clone()).collect();
        assert_eq!(parse(&packet(&many), SENDER).unwrap().len(), RECORDS / 2);
        let mut p = packet(&one);
        p[4] = 1;
        assert_eq!(parse(&p, SENDER), None);
    }
}
