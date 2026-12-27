use super::*;
use std::net::UdpSocket;

const CAPS: &str = "System.GetProperties";
const SETTING: &str = "Settings.GetSettingValue";

pub(super) fn udp() -> UdpSocket {
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    s
}
fn receive(s: &UdpSocket) -> Vec<u8> {
    let mut packet = [0; 512];
    let len = s.recv(&mut packet).unwrap();
    packet[..len].to_vec()
}
pub(super) fn quiet(s: &UdpSocket) {
    s.set_nonblocking(true).unwrap();
    assert_eq!(
        s.recv(&mut [0; 512]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    s.set_nonblocking(false).unwrap();
}
pub(super) fn action(s: &UdpSocket) -> String {
    let bytes = receive(s);
    assert_eq!(bytes[32], 1);
    assert_eq!(bytes.last(), Some(&0));
    String::from_utf8(bytes[33..bytes.len() - 1].to_vec()).unwrap()
}
fn setting(f: &mut Fake, p: &mut Peer, name: &str, value: Value) {
    assert_eq!(
        p.answer(SETTING, json!({"value":value})),
        json!({"setting":name})
    );
    f.ui.pump(12);
}
fn enable(f: &mut Fake, p: &mut Peer, s: &UdpSocket) {
    setting(f, p, "services.esenabled", json!(true));
    setting(f, p, "services.esallinterfaces", json!(true));
    quiet(s);
    setting(
        f,
        p,
        "services.esport",
        json!(s.local_addr().unwrap().port()),
    );
    assert_eq!(f.ui.toast(), Some("Command sent to Kodi"));
}
fn panel(f: &mut Fake, p: &mut Peer) {
    f.ui.keys("1");
    assert_eq!(
        p.answer(
            CAPS,
            json!({"cansuspend":true,"canshutdown":true,"canreboot":true})
        ),
        json!({"properties":["cansuspend","canshutdown","canreboot"]})
    );
    f.ui.pump(15);
}

#[test]
fn cec_direct_and_panel_validate_before_sending_once() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let s = udp();
    f.ui.keys("down 2").wait(580).keys("up 2");
    enable(&mut f, &mut p, &s);
    assert_eq!(action(&s), "CECActivateSource");
    quiet(&s);
    for (keys, cmd) in [
        ("enter", "CECActivateSource"),
        ("x\nenter", "CECStandby"),
        ("down\ndown\nenter", "CECToggleState"),
    ] {
        panel(&mut f, &mut p);
        f.ui.keys(keys);
        enable(&mut f, &mut p, &s);
        assert_eq!(action(&s), cmd);
        quiet(&s);
    }
}

#[test]
fn disabled_eventserver_interfaces_and_invalid_port_stop_the_command() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("2");
    setting(&mut f, &mut p, "services.esenabled", json!(false));
    assert!(f.ui.toast().unwrap().contains("Enable"));
    p.quiet();
    f.ui.keys("2");
    setting(&mut f, &mut p, "services.esenabled", json!(true));
    setting(&mut f, &mut p, "services.esallinterfaces", json!(false));
    assert!(f.ui.toast().unwrap().contains("other systems"));
    p.quiet();
    f.ui.keys("2");
    setting(&mut f, &mut p, "services.esenabled", json!(true));
    setting(&mut f, &mut p, "services.esallinterfaces", json!(true));
    setting(&mut f, &mut p, "services.esport", json!(65536));
    assert!(f.ui.toast().unwrap().contains("port"));
    p.quiet();
}

#[test]
fn two_named_alarms_are_replaced_and_cancelled_together() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let s = udp();
    for (index, minutes) in [(0, 15), (1, 30), (2, 60), (3, 90), (5, 0)] {
        panel(&mut f, &mut p);
        f.ui.keys("x\nx\nx\nenter");
        if index == 0 {
            screen(&mut f.ui, "sleep-timer");
        }
        f.ui.keys(&format!("{}enter", "down\n".repeat(index)));
        enable(&mut f, &mut p, &s);
        if minutes == 0 {
            assert_eq!(action(&s), "CancelAlarm(kzstop,true)");
            assert_eq!(action(&s), "CancelAlarm(kztv,true)");
        } else {
            assert_eq!(
                action(&s),
                format!(r#"AlarmClock(kzstop,"PlayerControl(Stop)",{minutes},silent)"#)
            );
            assert_eq!(
                action(&s),
                format!(r#"AlarmClock(kztv,"CECStandby",{minutes},silent)"#)
            );
        }
        quiet(&s);
        f.ui.keys("esc");
    }
}

#[test]
fn system_confirmation_cancel_then_confirm_and_expected_disconnect() {
    for (keys, method) in [
        ("r\nr\nr", "System.Suspend"),
        ("r\nr", "System.Shutdown"),
        ("r", "System.Reboot"),
    ] {
        let mut f = Fake::new();
        let mut p = f.connect();
        panel(&mut f, &mut p);
        if method == "System.Suspend" {
            screen(&mut f.ui, "power");
        }
        f.ui.keys(keys);
        if method == "System.Shutdown" {
            screen(&mut f.ui, "power-options");
        }
        f.ui.keys("f");
        assert!(f.ui.dialog().is_some());
        if method == "System.Shutdown" {
            screen(&mut f.ui, "shutdown-confirm");
        }
        f.ui.keys("z");
        p.quiet();
        f.ui.keys("f\nf");
        assert_eq!(p.recv(method)["params"], json!({}));
        f.ui.keys("h");
        p.recv("Input.Home");
        drop(p);
        f.ui.pump(20);
        assert_eq!(f.ui.toast(), Some("Power request sent"));
        assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    }
}

#[test]
fn only_true_system_permissions_create_rows() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("1");
    p.answer(
        CAPS,
        json!({"canshutdown":false,"cansuspend":null,"canreboot":true}),
    );
    f.ui.pump(15).keys("down\ndown\ndown\ndown\nenter\nenter");
    p.answer("System.Reboot", json!("OK"));
    f.ui.pump(20).keys("1");
    p.answer(CAPS, json!({}));
    f.ui.pump(20).keys("up\nenter");
    assert_eq!(f.ui.title(), "Sleep timer");
    p.quiet();
}

#[test]
fn switching_instance_discards_inflight_event_check() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut p = f.connect();
    let s = udp();
    f.ui.keys("2");
    setting(&mut f, &mut p, "services.esenabled", json!(true));
    setting(&mut f, &mut p, "services.esallinterfaces", json!(true));
    let req = p.recv(SETTING);
    p.write(
        json!({"id":req["id"],"result":{"value":s.local_addr().unwrap().port()}})
            .to_string()
            .as_bytes(),
    );
    f.ui.keys("w");
    let mut next = hosts.connect(&mut f, 1);
    next.quiet();
    quiet(&s);
}

#[test]
fn first_connection_learns_and_persists_mac_then_wake_offline_after_restart() {
    let s = udp();
    let port = s.local_addr().unwrap().port();
    let table = format!("{} 0x1 0x2 02:00:00:00:00:11 * test", Ipv4Addr::LOCALHOST);
    let (mut f, hosts) = Hosts::with_network(&[""], 0, 8080, port, table);
    let p = f.connect();
    assert_eq!(hosts.saved()["instances"][0]["mac"], "02:00:00:00:00:11");
    drop(p);
    f.ui =
        Driver::new(Remote::with_file(hosts.file.clone()).with_loopback_wake(port, String::new()));
    let p = f.connect();
    drop(p);
    f.ui.pump(25);
    screen(&mut f.ui, "offline-wake");
    f.ui.keys("3\n3");
    let packet = receive(&s);
    assert_eq!(&packet[..6], &[255; 6]);
    assert_eq!(&packet[6..], &[2, 0, 0, 0, 0, 17].repeat(16));
    quiet(&s);
    f.ui.wait(2500);
    screen(&mut f.ui, "wake-wait");
    let mut next = f.connect();
    f.ui.keys("h");
    next.answer("Input.Home", json!("OK"));
    quiet(&s);
}

#[test]
fn manual_mac_validation_no_mac_and_wake_timeout() {
    let s = udp();
    let (mut f, hosts) = Hosts::with_network(
        &[""],
        0,
        8080,
        s.local_addr().unwrap().port(),
        String::new(),
    );
    let p = f.connect();
    drop(p);
    f.ui.pump(20).keys("3");
    assert!(f.ui.toast().unwrap().contains("No MAC"));
    f.ui.keys("p\nenter\ntab\ntab\ntab\ntab\ntab\ntab\ntype ff\nenter");
    assert!(f.ui.toast().unwrap().contains("hexadecimal"));
    f.ui.keys("backspace\nbackspace\ntype 020000000022");
    f.ui.wait(3000);
    screen(&mut f.ui, "edit-wake");
    f.ui.keys("enter\nesc\n1\nenter");
    assert_eq!(hosts.saved()["instances"][0]["mac"], "02:00:00:00:00:22");
    assert_eq!(receive(&s).last(), Some(&34));
    f.ui.wait(90000);
    assert_eq!(f.ui.toast(), Some("Kodi did not respond to wake"));
    quiet(&s);
}

#[test]
fn switch_cancels_wake_and_never_uses_another_hosts_mac() {
    let s = udp();
    let arp = format!("{} 0x1 0x2 02:00:00:00:00:33 * test", Ipv4Addr::LOCALHOST);
    let (mut f, hosts) = Hosts::with_network(
        &[LIVING, STUDY],
        0,
        8080,
        s.local_addr().unwrap().port(),
        arp,
    );
    let p = f.connect();
    assert!(hosts.saved()["instances"][1]["mac"].is_null());
    drop(p);
    f.ui.pump(20).keys("3");
    assert_eq!(receive(&s).last(), Some(&51));
    f.ui.keys("w\n3");
    assert_eq!(f.ui.title(), STUDY);
    assert!(f.ui.toast().unwrap().contains("No MAC"));
    f.ui.wait(90000);
    assert_eq!(f.ui.toast(), None);
    quiet(&s);
}

#[test]
fn a_mac_learned_while_editing_lands_in_its_own_field() {
    let arp = format!("{} 0x1 0x2 02:00:00:00:00:33 * test", Ipv4Addr::LOCALHOST);
    let (mut f, hosts) = Hosts::with_network(&[LIVING, STUDY], 0, 8080, 0, arp);
    f.ui.keys("p\nenter");
    let _p = f.connect();
    screen(&mut f.ui, "edit-learned-mac");
    f.ui.keys("tab\ntab\ntab\ntab\ntype jo\nenter");
    let saved = hosts.saved()["instances"][0].clone();
    assert_eq!(saved["http_user"], "jo");
    assert_eq!(saved["mac"], "02:00:00:00:00:33");
}

#[test]
fn fresh_session_rejects_an_old_power_confirmation() {
    let mut f = Fake::new();
    let mut p = f.connect();
    panel(&mut f, &mut p);
    f.ui.keys("up\nenter");
    assert!(f.ui.dialog().is_some());
    drop(p);
    f.ui.pump(20).wait(1000);
    let mut next = f.connect();
    next.answer(CAPS, json!({"canreboot":true}));
    f.ui.pump(20).keys("enter");
    next.quiet();
}

#[test]
fn wake_retries_after_two_seconds_without_repeating_udp() {
    let s = udp();
    let arp = format!("{} 0x1 0x2 02:00:00:00:00:44 * test", Ipv4Addr::LOCALHOST);
    let (mut f, _hosts) = Hosts::with_network(&[""], 0, 8080, s.local_addr().unwrap().port(), arp);
    let p = f.connect();
    drop(p);
    f.ui.pump(20).keys("3");
    receive(&s);
    for _ in 0..4 {
        let p = f.accept();
        drop(p);
        f.ui.pump(15).wait(2000);
    }
    let mut p = f.connect();
    p.quiet();
    quiet(&s);
}
