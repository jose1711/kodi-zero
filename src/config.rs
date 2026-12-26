use crate::ir::Codes;
use crate::wake::Mac;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

pub const LIMIT: usize = 12;
pub const HTTP_PORT: u16 = 8080;
pub const DEFAULT_PORT: u16 = 9090;
type Invalid = (usize, &'static str);

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub http_port: u16,
    pub mac: Option<Mac>,
    // Runtime-only Kodi VFS root, deliberately omitted from settings.json.
    pub log_root: Option<&'static str>,
    // Buttons of the TV this Kodi is connected to.
    pub ir: Codes,
}

impl Instance {
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.host
        } else {
            &self.name
        }
    }

    pub fn parse(host: &str, port: &str, name: &str) -> Result<Self, Invalid> {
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
        let name = name.trim();
        if name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err((2, "Use up to 64 characters for the name"));
        }
        Ok(Self {
            name: name.into(),
            host: host.into(),
            port,
            http_port: HTTP_PORT,
            mac: None,
            log_root: None,
            ir: Codes::default(),
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let name = match v.get("name") {
            None | Some(Value::Null) => "",
            Some(value) => value.as_str()?,
        };
        let mut item = Self::parse(v["host"].as_str()?, &v["port"].to_string(), name).ok()?;
        if let Some(port) = v["http_port"].as_u64().filter(|n| (1..=65535).contains(n)) {
            item.http_port = port as u16;
        }
        item.mac = v["mac"].as_str().and_then(Mac::parse);
        item.ir = Codes::from_json(&v["ir"]);
        Some(item)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub instances: Vec<Instance>,
    pub active: usize,
    pub step: i32,
    pub classic: bool,
    pub fanart: bool,
    /// Rows of the menu that stay when 8 is held.
    pub pins: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            instances: vec![],
            active: 0,
            step: 10,
            classic: false,
            fanart: true,
            pins: vec![],
        }
    }
}

impl Config {
    pub fn current(&self) -> Option<&Instance> {
        self.instances.get(self.active)
    }

    pub fn parse_step(step: &str) -> Result<i32, &'static str> {
        step.parse()
            .ok()
            .filter(|s| (1..=600).contains(s))
            .ok_or("Step must be 1 to 600 seconds")
    }

    pub fn parse(host: &str, port: &str, step: &str) -> Result<Self, Invalid> {
        Ok(Self {
            instances: vec![Instance::parse(host, port, "")?],
            step: Self::parse_step(step).map_err(|msg| (2, msg))?,
            ..Self::default()
        })
    }

    pub fn remove(&mut self, index: usize) {
        self.instances.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if self.active == self.instances.len() {
            self.active = 0;
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let v: Value = serde_json::from_reader(File::open(path).ok()?.take(1 << 18)).ok()?;
        let mut cfg = Self {
            classic: v["classic"] == true,
            fanart: v["fanart"].as_bool().unwrap_or(true),
            pins: v["pins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p.as_str().filter(|p| p.len() <= 200))
                .take(64)
                .map(Into::into)
                .collect(),
            ..Self::default()
        };
        if let Ok(step) = Self::parse_step(&v["step"].to_string()) {
            cfg.step = step;
        }
        if let Some(items) = v["instances"].as_array() {
            // The on-disk index counts even entries that failed validation.
            for (i, item) in items.iter().enumerate() {
                if let Some(instance) = Instance::from_json(item) {
                    if v["active"].as_u64() == Some(i as u64) {
                        cfg.active = cfg.instances.len();
                    }
                    cfg.instances.push(instance);
                    if cfg.instances.len() == LIMIT {
                        break;
                    }
                }
            }
        } else {
            cfg.instances.push(Instance::from_json(&v)?);
        }
        Some(cfg)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut f = File::create(&tmp)?;
        let items: Vec<_> = self
            .instances
            .iter()
            .map(|k| json!({"host":k.host,"port":k.port,"name":k.name,"http_port":k.http_port,"mac":k.mac.map(Mac::text),"ir":k.ir.json()}))
            .collect();
        let data = json!({
            "instances": items,
            "active": self.active,
            "step": self.step,
            "classic": self.classic,
            "fanart": self.fanart,
            "pins": self.pins,
        });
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
        let mut cfg = Config::parse(" demo.invalid ", "9090", "15").unwrap();
        cfg.pins = vec!["TvOn".into(), "Log".into()];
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

    #[test]
    fn invalid_entries_preserve_valid_selection_and_fallback() {
        let path = std::env::temp_dir().join(format!("items-{}.json", std::process::id()));
        let mut data = json!({"step":0,"instances":[
            null,
            {"host":"one.invalid","port":9090},
            {"host":"bad host","port":1234},
            {"host":"two.invalid","port":0},
            {"host":"three.invalid","port":7777,"name":"  Čítacia izba  "}
        ]});
        for (index, expected) in [(4, 1), (3, 0), (99, 0), (-1, 0)] {
            data["active"] = index.into();
            fs::write(&path, data.to_string()).unwrap();
            let cfg = Config::load(&path).unwrap();
            assert_eq!(cfg.instances.len(), 2);
            assert_eq!(cfg.active, expected);
            assert_eq!(cfg.instances[0].label(), "one.invalid");
            assert_eq!(cfg.instances[1].label(), "Čítacia izba");
            assert_eq!(cfg.step, 10);
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn full_list_round_trips_with_long_unicode_names_and_limits() {
        let path = std::env::temp_dir().join(format!("limit-{}.json", std::process::id()));
        let name = "Ľščť".repeat(16);
        let host = "a".repeat(240);
        let k = Instance::parse(&host, "9090", &name).unwrap();
        assert!(Instance::parse(&host, "9090", &(name + "a")).is_err());
        let mut cfg = Config {
            instances: vec![k.clone(); LIMIT],
            active: LIMIT - 1,
            step: 600,
            classic: true,
            fanart: false,
            pins: vec![],
        };
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), cfg);
        cfg.instances.push(k);
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().instances.len(), LIMIT);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn http_port_defaults_on_both_legacy_formats_and_round_trips() {
        let path = std::env::temp_dir().join(format!("http-{}.json", std::process::id()));
        let old = json!({"host":"demo.invalid","port":9090,"step":15});
        for value in [old.clone(), json!({"active":0,"instances":[old],"step":15})] {
            fs::write(&path, value.to_string()).unwrap();
            let mut cfg = Config::load(&path).unwrap();
            assert!(!cfg.classic);
            assert!(cfg.fanart);
            cfg.fanart = false;
            cfg.classic = true;
            assert_eq!(cfg.current().unwrap().http_port, 8080);
            assert_eq!(cfg.current().unwrap().mac, None);
            cfg.instances[0].mac = Mac::parse("020000000042");
            cfg.instances[0].http_port = 5432;
            cfg.save(&path).unwrap();
            assert_eq!(Config::load(&path), Some(cfg));
        }
        fs::remove_file(path).unwrap();
    }
}
