//! The methods of Kodi, one of them run, and its answer.
use super::features::{body, respond, Web};
use super::*;

const LIST: &str = "JSONRPC.Introspect";

fn known() -> Value {
    json!({"methods":{
        "Application.GetProperties":{"description":"Retrieves the values of the given properties",
            "permission":"ReadData","params":[{"name":"properties","required":true,"type":"array",
            "items":{"type":"string","enums":["volume","muted","name","version","language"]}}]},
        "JSONRPC.Ping":{"description":"Ping responder","permission":"ReadData","params":[]},
        "Player.SetSpeed":{"description":"Set the speed","permission":"ControlPlayback","params":[
            {"name":"playerid","required":true,"type":"integer"},
            {"name":"speed","required":true,"type":"integer"}]},
        "System.Reboot":{"description":"Reboots the system","permission":"ControlPower","params":[]}
    },"types":{}})
}

fn until(ui: &mut Driver, before: &[u16]) {
    let end = Instant::now() + Duration::from_secs(3);
    while body(ui) == before {
        assert!(Instant::now() < end, "nothing came");
        ui.pump(10);
    }
}

fn open() -> (Fake, Hosts, Peer, Web) {
    let (mut f, hosts, p, web) = Web::new();
    f.ui.keys("shift+r");
    screen(&mut f.ui, "explorer-loading");
    let loading = body(&mut f.ui);
    let asked = web.answer(LIST, known());
    assert_eq!(asked["getdescriptions"], true);
    until(&mut f.ui, &loading);
    screen(&mut f.ui, "explorer-list");
    (f, hosts, p, web)
}

fn title(f: &Fake) -> Option<String> {
    f.ui.dialog().map(|(title, _)| title.to_owned())
}

#[test]
fn a_method_is_found_read_and_run() {
    let (mut f, _hosts, mut p, web) = open();
    let list = body(&mut f.ui);
    // Q adds nothing to a queue here.
    f.ui.keys("q");
    p.no_command();
    f.ui.keys("t\ntype getprop\nenter\nf");
    screen(&mut f.ui, "explorer-method");
    let method = body(&mut f.ui);
    assert!(method != list);
    f.ui.keys("f");
    assert_eq!(title(&f).as_deref(), Some("GetProperties"));
    f.ui.keys("type volume,muted");
    screen(&mut f.ui, "explorer-values");
    f.ui.keys("enter");
    let waiting = body(&mut f.ui);
    let asked = web.answer(
        "Application.GetProperties",
        json!({"muted":false,"volume":70,"tags":[{"id":1,"name":"One"}],"long":"word ".repeat(200)}),
    );
    assert_eq!(asked, json!({"properties":["volume","muted"]}));
    until(&mut f.ui, &waiting);
    screen(&mut f.ui, "explorer-answer");
    let answer = body(&mut f.ui);
    f.ui.keys("x");
    assert!(body(&mut f.ui) != answer);
    f.ui.keys("r");
    assert!(body(&mut f.ui) == answer);
    // What was typed is there for the next time.
    f.ui.keys("z\nf\nenter");
    let asked = web.answer("Application.GetProperties", json!("OK"));
    assert_eq!(asked, json!({"properties":["volume","muted"]}));
    f.ui.pump(40).keys("z");
    assert!(body(&mut f.ui) == method);
    f.ui.keys("z\nesc");
    assert_eq!(f.ui.title(), "Living room");
    // The methods are kept.
    f.ui.keys("shift+r");
    assert!(body(&mut f.ui) == list);
    assert!(web.0.accept().is_err());
    p.no_command();
}

#[test]
fn a_change_in_kodi_needs_a_yes() {
    let (mut f, _hosts, _p, web) = open();
    f.ui.keys("t\ntype reboot\nenter\nf\nf");
    assert_eq!(title(&f).as_deref(), Some("Run it in Kodi?"));
    screen(&mut f.ui, "explorer-confirm");
    f.ui.keys("esc").pump(30);
    assert!(title(&f).is_none() && web.0.accept().is_err());
    f.ui.keys("f\nenter");
    assert_eq!(web.answer("System.Reboot", json!("OK")), json!({}));
    f.ui.pump(30);
    f.ui.keys("z\nz\nt\ntype x\nesc\nt\ntype setspeed\nenter\nf\nf");
    // Wrong values come back with the reason.
    f.ui.keys("enter");
    assert_eq!(
        f.ui.dialog(),
        Some(("SetSpeed", Some("A value is missing after =")))
    );
    screen(&mut f.ui, "explorer-wrong");
    assert!(web.0.accept().is_err());
}

#[test]
fn a_refusal_shows_and_leaving_stops_waiting() {
    let (mut f, _hosts, _p, web) = open();
    f.ui.keys("t\ntype ping\nenter\nf");
    let method = body(&mut f.ui);
    f.ui.keys("f");
    let waiting = body(&mut f.ui);
    let (request, stream) = web.post("JSONRPC.Ping");
    respond(
        stream,
        json!({"id":request["id"],"error":{"code":-32601,"message":"Method not found."}})
            .to_string()
            .as_bytes(),
    );
    until(&mut f.ui, &waiting);
    screen(&mut f.ui, "explorer-refused");
    f.ui.keys("z\nf");
    let (request, stream) = web.post("JSONRPC.Ping");
    f.ui.keys("z");
    assert!(body(&mut f.ui) == method);
    respond(
        stream,
        json!({"id":request["id"],"result":"pong"})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(40);
    assert!(body(&mut f.ui) == method);
}

#[test]
fn a_kodi_without_the_list_can_be_asked_again() {
    let (mut f, _hosts, _p, web) = Web::new();
    f.ui.keys("shift+r");
    let loading = body(&mut f.ui);
    web.answer(LIST, json!({}));
    until(&mut f.ui, &loading);
    screen(&mut f.ui, "explorer-none");
    let none = body(&mut f.ui);
    f.ui.keys("f");
    web.answer(LIST, known());
    until(&mut f.ui, &none);
    f.ui.pump(30).keys("t\ntype ping\nenter\nf\nf");
    web.answer("JSONRPC.Ping", json!("pong"));
}
