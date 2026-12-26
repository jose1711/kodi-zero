//! Treat the tail as untrusted. Only the worker sees the original bytes.

fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let control = match c {
            '\x1b' => chars.next(),
            '\u{9b}' => Some('['),
            '\u{9d}' => Some(']'),
            '\t' => {
                out.push(' ');
                continue;
            }
            c if c.is_control()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                continue
            }
            c => {
                out.push(c);
                continue;
            }
        };
        match control {
            Some('[') => {
                chars.find(|c| ('@'..='~').contains(c));
            }
            Some(']' | 'P' | '^' | '_') => {
                let mut esc = false;
                for c in chars.by_ref() {
                    if c == '\x07' || c == '\u{9c}' || (esc && c == '\\') {
                        break;
                    }
                    esc = c == '\x1b';
                }
            }
            _ => {}
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let mut text = clean(text);
    // Kodi can nest a URL inside an escaped plug-in or image URL.
    for _ in 0..5 {
        let mut bytes = text.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        while let Some((&c, rest)) = bytes.split_first() {
            // JSON can escape the key itself, or punctuation in a URL.
            if let [b'%', a, b, tail @ ..] | [b'\\', b'u', b'0', b'0', a, b, tail @ ..] = bytes {
                if let (Some(a), Some(b)) = ((*a as char).to_digit(16), (*b as char).to_digit(16)) {
                    decoded.push((a * 16 + b) as u8);
                    bytes = tail;
                    continue;
                }
            }
            decoded.push(c);
            bytes = rest;
        }
        if decoded.len() == text.len() {
            return Some(text.replace("\\/", "/"));
        }
        text = clean(&String::from_utf8_lossy(&decoded));
    }
    None
}

// Keep the diagnostic prefix. Once a field could contain a secret, there
// is no reliable end delimiter (quoted values, cookies, nested URLs, etc.).
fn mask(text: &str, continuation: &mut bool) -> String {
    const KEYS: [&str; 9] = [
        "token", "pass", "pwd", "secret", "auth", "key", "session", "sid", "cookie",
    ];
    let lower = text.to_ascii_lowercase();
    let mut cut = lower.find(['?', '&', '|']).unwrap_or(text.len());
    for path in ["/live/", "/movie/", "/series/"] {
        if let Some(i) = lower.find(path) {
            cut = cut.min(i + path.len());
        }
    }
    if let Some(i) = KEYS.iter().filter_map(|k| lower.find(k)).min() {
        if let Some(n) = lower[i..].find([':', '=']) {
            let start = i + n + 1;
            // A pretty-printed JSON field may put the sensitive value
            // on subsequent lines. Hide it until the next Kodi header.
            let value = text[start..].trim();
            *continuation = value.is_empty() || value.starts_with(['[', '{']);
            cut = cut.min(start);
        }
    }
    let mut out = String::new();
    let mut start = 0;
    if let Some(at) = text.rfind('@') {
        // The beginning of userinfo may be missing, escaped or contain spaces.
        if at >= cut {
            return "***".into();
        }
        out.push_str("***@");
        start = at + 1;
    }
    out.push_str(&text[start..cut]);
    if cut < text.len() {
        out.push_str("***");
    }
    out
}

pub fn message(text: &str, continuation: &mut bool) -> String {
    if *continuation {
        return "***".into();
    }
    decode(text).map_or_else(|| "***".into(), |s| mask(&s, continuation))
}

#[cfg(test)]
mod tests {
    fn message(text: &str) -> String {
        super::message(text, &mut false)
    }
    #[test]
    fn credentials_parameters_and_headers_never_survive() {
        for raw in [
            "http://HIDDEN:HIDDEN@demo.invalid/path",
            "HIDDEN:HIDDEN@demo.invalid/data",
            "https://HIDDEN:HIDDEN@demo.invalid x http://HIDDEN:HIDDEN@demo.invalid",
            "http://demo.invalid/a?ordinary=HIDDEN&x=HIDDEN",
            "rest&field=HIDDEN and another?x=HIDDEN",
            "stream|User-Agent=HIDDEN&Referer=HIDDEN",
            "https://demo.invalid/LIVE/HIDDEN/HIDDEN/a",
            "/movie/HIDDEN/HIDDEN/ /series/HIDDEN/HIDDEN/",
            r#"https:\/\/demo.invalid\/series\/HIDDEN\/HIDDEN\/a"#,
            "http%3A%2F%2FHIDDEN%3AHIDDEN%40demo.invalid",
            "%252Flive%252FHIDDEN%252FHIDDEN%252Ftest",
            "path%3Fid%3DHIDDEN%26something%3DHIDDEN",
            "file%7cReferer%3dHIDDEN",
            "Authorization: Bearer HIDDEN",
            "Cookie: a=HIDDEN; b=HIDDEN",
            "access_to%6ben%3DHIDDEN",
            "userPassWord = HIDDEN pwd: HIDDEN",
            "'pwd': 'HIDDEN HIDDEN'",
            r#"{"clientSecret": "HIDDEN", "key": "HIDDEN"}"#,
            r#"{ "apiKey" : "HIDDEN" }"#,
            "session_id: HIDDEN",
            r#"{"accessT\u006fken": "HIDDEN"}"#,
            "mySid='HIDDEN'",
            "pa\x1b[31mss\x1b[0m=HIDDEN",
        ] {
            let safe = message(raw);
            assert!(!safe.contains("HIDDEN") && safe.contains("***"));
        }
    }

    #[test]
    fn ansi_control_and_invalid_encoded_bytes() {
        assert_eq!(
            message("\x1b[32mŽilina\x1b[0m\x00\x1b]0;title\x07 OK"),
            "Žilina OK"
        );
        assert_eq!(message("a%1B%5B31mb%0d%00%ff"), "ab�");
        assert_eq!(message("Open /movie/user/pass/7"), "Open /movie/***");
    }
}
