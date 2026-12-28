//! Only the current broadcast. All comparisons use UTC, including across
//! a change of local time or a programme that runs past midnight.
use crate::state::label;
use gh0st_app::rt::local_at;
use serde_json::Value;

#[derive(Clone)]
pub struct Programme {
    pub title: String,
    start: i64,
    pub end: i64,
}

impl Programme {
    pub fn parse(v: &Value) -> Option<Self> {
        let start = utc(v["starttime"].as_str()?)?;
        let end = utc(v["endtime"].as_str()?)?;
        let title = label(&v["title"]);
        (start < end && !title.is_empty()).then_some(Self { title, start, end })
    }

    pub fn current(&self, now: i64) -> bool {
        (self.start..self.end).contains(&now)
    }

    pub fn progress(&self, now: i64, width: i32) -> i32 {
        let elapsed = now.clamp(self.start, self.end) - self.start;
        (elapsed * i64::from(width) / (self.end - self.start)) as i32
    }

    pub fn times(&self) -> String {
        let (a, b) = (local_at(self.start), local_at(self.end));
        format!(
            "{:02}:{:02}–{:02}:{:02}",
            a.hour, a.minute, b.hour, b.minute
        )
    }
}

// Kodi supplies a fixed Gregorian UTC date with no offset. Validate before
// indexing or converting, so a malformed date never rolls into another day.
fn utc(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 19
        || !bytes.iter().zip(b"0000-00-00 00:00:00").all(|(c, mask)| {
            if *mask == b'0' {
                c.is_ascii_digit()
            } else {
                c == mask
            }
        })
    {
        return None;
    }
    let y = text[..4].parse::<i64>().ok()?;
    let pair = |i: usize| i64::from(bytes[i] - b'0') * 10 + i64::from(bytes[i + 1] - b'0');
    let (m, d, h, min, s) = (pair(5) as usize, pair(8), pair(11), pair(14), pair(17));
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [
        31,
        28 + i64::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if y < 1970
        || !(1..=12).contains(&m)
        || !(1..=months[m - 1]).contains(&d)
        || h >= 24
        || min >= 60
        || s >= 60
    {
        return None;
    }
    let leaps = |y: i64| y / 4 - y / 100 + y / 400;
    let days =
        (y - 1970) * 365 + leaps(y - 1) - leaps(1969) + months[..m - 1].iter().sum::<i64>() + d - 1;
    Some(((days * 24 + h) * 60 + min) * 60 + s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn utc_validation_and_progress() {
        assert_eq!(utc("1970-01-01 00:00:00"), Some(0));
        assert_eq!(utc("2026-12-26 07:45:00"), Some(1_798_271_100));
        assert!(utc("2000-02-29 12:00:00").is_some());
        for s in [
            "",
            "2026-01-01",
            "2026-00-12 12:13:14",
            "2026-02-29 00:00:00",
            "2100-02-29 01:01:01",
            "2026-05-01 24:00:00",
            "2026-12-01 12:60:00",
            "2026-11-31 00:00:00",
            "2026-12-30 22:12:60",
            "2026-01-01 12:22:é",
        ] {
            assert_eq!(utc(s), None);
        }
        let mut v = json!({"title":"[B]Café[/B]","starttime":"2026-12-26 07:45:00","endtime":"2026-12-26 09:10:00","progresspercentage":84});
        let p = Programme::parse(&v).unwrap();
        assert_eq!(p.title, "Café");
        assert!(!p.current(p.start - 1));
        assert!(p.current(p.start));
        assert!(!p.current(p.end));
        assert_eq!(p.progress(p.start, 100), 0);
        assert_eq!(p.progress(p.start + 2550, 100), 50);
        assert_eq!(p.progress(p.end + 1, 100), 100);
        for bad in [Value::Null, json!({}), json!([])] {
            assert!(Programme::parse(&bad).is_none());
        }
        v["endtime"] = v["starttime"].take();
        v["starttime"] = json!("2026-12-26 08:00:00");
        assert!(Programme::parse(&v).is_none());
        v["starttime"] = json!("2026-12-26 07:00:00");
        v["title"] = json!("  ");
        assert!(Programme::parse(&v).is_none());
    }

    #[test]
    fn bratislava_winter_summer_midnight_and_dst_change() {
        // TZ is process-wide. Set it only on a child running this one test.
        if std::env::var("TZ").as_deref() != Ok("Europe/Bratislava") {
            assert!(std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "programme::tests::bratislava_winter_summer_midnight_and_dst_change"
                ])
                .env("TZ", "Europe/Bratislava")
                .status()
                .unwrap()
                .success());
            return;
        }
        for (start, end, expected) in [
            ("2026-12-26 07:45:00", "2026-12-26 09:10:00", "08:45–10:10"),
            ("2026-06-26 07:45:00", "2026-06-26 09:10:00", "09:45–11:10"),
            ("2026-12-31 22:15:00", "2026-12-31 23:30:00", "23:15–00:30"),
            ("2026-03-29 00:30:00", "2026-03-29 01:30:00", "01:30–03:30"),
            ("2026-10-25 00:15:00", "2026-10-25 01:45:00", "02:15–02:45"),
        ] {
            let p =
                Programme::parse(&json!({"title":"Test","starttime":start,"endtime":end})).unwrap();
            assert_eq!(p.times(), expected);
        }
    }
}
