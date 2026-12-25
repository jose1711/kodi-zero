use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub step: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 9090,
            step: 10,
        }
    }
}

impl Config {
    pub fn parse(host: &str, port: &str, step: &str) -> Result<Self, (usize, &'static str)> {
        let host = host.trim();
        if host.is_empty()
            || host.len() > 253
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
                && host.parse::<std::net::Ipv6Addr>().is_err()
        {
            return Err((0, "Enter a host name or IP address"));
        }
        let port = port
            .parse()
            .ok()
            .filter(|&p| p > 0)
            .ok_or((1, "Port must be 1 to 65535"))?;
        let step = step
            .parse()
            .ok()
            .filter(|s| (1..=600).contains(s))
            .ok_or((2, "Step must be 1 to 600 seconds"))?;
        Ok(Self {
            host: host.into(),
            port,
            step,
        })
    }

    pub fn load(path: &Path) -> Option<Self> {
        let v: Value = serde_json::from_reader(File::open(path).ok()?.take(4096)).ok()?;
        Self::parse(
            v["host"].as_str()?,
            &v["port"].to_string(),
            &v["step"].to_string(),
        )
        .ok()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut f = File::create(&tmp)?;
        let data = json!({"host":self.host,"port":self.port,"step":self.step});
        f.write_all(data.to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_round_trip_and_recover() {
        let path = std::env::temp_dir().join(format!("config-{}.json", std::process::id()));
        for bad in [
            "{",
            "null",
            r#"{"host":"demo.invalid","port":99999,"step":1}"#,
        ] {
            fs::write(&path, bad).unwrap();
            assert!(Config::load(&path).is_none());
        }
        let cfg = Config::parse(" demo.invalid ", "9090", "15").unwrap();
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path), Some(cfg));
        assert!(!path.with_extension("tmp").exists());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn no_urls_or_invalid_ranges() {
        for args in [
            ("", "1", "1"),
            ("tcp://demo.invalid", "1", "1"),
            ("a", "0", "1"),
            ("a", "1", "-1"),
            ("a", "1", "601"),
        ] {
            assert!(Config::parse(args.0, args.1, args.2).is_err());
        }
    }
}
