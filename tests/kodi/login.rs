//! A Kodi web server that asks for a login.
use super::features::{respond, Web};
use super::*;
use std::net::TcpStream;

const TABS: &str = "tab\ntab\ntab\ntab";

fn denied(mut s: TcpStream) {
    s.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"Kodi\"\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
}

/// The Authorization header of the next request, and its stream.
fn next(web: &Web) -> (Option<String>, TcpStream) {
    let (header, reader) = web.accept();
    let mut found = header
        .lines()
        .filter_map(|l| l.strip_prefix("Authorization: "));
    let auth = found.next().map(str::to_owned);
    assert_eq!(found.next(), None);
    (auth, reader.into_inner())
}

#[test]
fn a_refused_request_asks_for_a_login_and_then_carries_it() {
    let (mut f, hosts, mut p, web) = Web::new();
    f.ui.keys("9");
    let (auth, s) = next(&web);
    assert_eq!(auth, None);
    denied(s);
    f.ui.pump(30);
    let hint = "Kodi wants a login. Check HTTP user and password in P";
    assert_eq!(f.ui.toast(), Some(hint));
    screen(&mut f.ui, "login-needed");
    f.ui.keys("esc\np\nenter")
        .keys(TABS)
        .keys("type a:b\nenter");
    assert!(f.ui.toast().unwrap().contains("no colon"));
    // A blank name is Kodi's own default.
    f.ui.keys("backspace\nbackspace\nbackspace\ntab\ntype ab?~");
    f.ui.wait(6000);
    screen(&mut f.ui, "edit-login");
    f.ui.keys("enter\nesc");
    let saved = hosts.saved();
    assert_eq!(saved["instances"][0]["http_password"], "ab?~");
    assert_eq!(saved["instances"][1]["http_password"], "");
    // The session on the other port goes on.
    f.ui.keys("h");
    p.answer("Input.Home", json!("OK"));
    f.ui.keys("9");
    let (auth, s) = next(&web);
    assert_eq!(auth.as_deref(), Some("Basic a29kaTphYj9+"));
    respond(s, br#"{"id":999,"result":{}}"#);
    // The other Kodi never sees it.
    f.ui.pump(30).keys("esc\nw");
    let _p = hosts.connect(&mut f, 1);
    f.ui.keys("9");
    assert_eq!(next(&web).0, None);
}

#[test]
fn pictures_and_the_log_carry_the_login() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("p\nenter")
        .keys(TABS)
        .keys("type jo\ntab\ntype x\nenter\nesc");
    let expected = Some("Basic am86eA==");
    f.ui.keys("0");
    p.answer(
        "Favourites.GetFavourites",
        json!({"favourites":[{"title":"One","type":"media","path":"/one.mkv","thumbnail":"image://one/"}]}),
    );
    f.ui.pump(20).wait(200);
    let (auth, s) = next(&web);
    assert_eq!(auth.as_deref(), expected);
    denied(s);
    f.ui.pump(30)
        .keys("esc\n8")
        .keys(&"down\n".repeat(10))
        .keys("enter");
    assert!(!f.ui.menu_open());
    let (auth, s) = next(&web);
    assert_eq!(auth.as_deref(), expected);
    denied(s);
    f.ui.pump(30);
    screen(&mut f.ui, "log-login");
}

#[test]
fn another_host_does_not_get_the_login() {
    let (mut f, hosts, _p, _web) = Web::new();
    let login = |hosts: &Hosts| {
        let k = hosts.saved()["instances"][1].clone();
        (
            k["host"].clone(),
            k["http_user"].clone(),
            k["http_password"].clone(),
        )
    };
    // The second Kodi, so that nothing reconnects meanwhile.
    f.ui.keys("p\nx\nenter")
        .keys(TABS)
        .keys("type jo\ntab\ntype x\nenter");
    assert_eq!(login(&hosts).2, "x");
    f.ui.keys("enter\ntype 0\nenter");
    assert_eq!(login(&hosts), (json!("127.0.0.10"), json!(""), json!("")));
    assert_eq!(f.ui.toast(), Some("New host. Enter its HTTP login again"));
    // A login typed together with the host is meant for it.
    f.ui.keys("enter\ntype 0")
        .keys(TABS)
        .keys("type jo\ntab\ntype y\nenter");
    assert_eq!(
        login(&hosts),
        (json!("127.0.0.100"), json!("jo"), json!("y"))
    );
    // A new name does not carry the old password along.
    f.ui.keys("enter\nbackspace")
        .keys(TABS)
        .keys("type k\nenter");
    assert_eq!(
        login(&hosts),
        (json!("127.0.0.10"), json!("jok"), json!(""))
    );
    assert_eq!(f.ui.toast(), Some("New host. Enter its HTTP login again"));
    f.ui.keys("enter").keys(TABS).keys("tab\ntype y\nenter");
    // Any other change keeps it.
    f.ui.keys("enter\ntab\ntab\ntype B\nenter");
    assert_eq!(login(&hosts).2, "y");
}
