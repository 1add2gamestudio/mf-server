//! Region-aware relay selection (mf-server addition).
//!
//! Client IPs are mapped to a region (hk/us/uk/kr) through a GeoIP country
//! database (DB-IP Lite, CC BY 4.0, see NOTICE) plus a country -> region table.
//! A routing table (TOML, `config/relay-regions.example.toml`) then maps the
//! region pair to an ordered list of preferred relay regions. Only relays that
//! are currently alive are ever returned; if nothing matches, the caller falls
//! back to round-robin over the alive relays.

use serde_derive::Deserialize;
use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Resolves an IP address to a region code such as "hk". Abstracted for tests.
pub trait RegionResolver: Send + Sync {
    fn region_of(&self, ip: IpAddr) -> Option<String>;
}

#[derive(Debug, Default, Deserialize, Clone)]
pub struct RelayEntry {
    pub addr: String,
    pub region: String,
}

#[derive(Debug, Default, Deserialize, Clone)]
pub struct GeoConfig {
    /// Path of the DB-IP Lite country MMDB file.
    #[serde(default)]
    pub db_path: String,
    /// Relay address (as given to `-r`) -> region.
    #[serde(default)]
    pub relay: Vec<RelayEntry>,
    /// Extra / overriding ISO country code -> region entries.
    #[serde(default)]
    pub countries: HashMap<String, String>,
    /// "a-b" (unordered region pair; "a-a" for same region) -> ordered relay regions.
    #[serde(default)]
    pub routes: HashMap<String, Vec<String>>,
}

impl GeoConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("invalid region config: {e}"))
    }
}

/// Built-in country -> region table; `GeoConfig::countries` overrides it.
pub fn default_country_region(cc: &str) -> Option<&'static str> {
    Some(match cc {
        // Mainland China: no mainland relay is deployed by default, use Hong Kong.
        "CN" => "hk",
        "HK" | "MO" | "TW" | "SG" | "MY" | "TH" | "VN" | "PH" | "ID" => "hk",
        "KR" | "JP" | "KP" => "kr",
        "GB" | "IE" | "FR" | "DE" | "NL" | "BE" | "ES" | "IT" | "PT" | "CH" | "AT" | "SE"
        | "NO" | "DK" | "FI" | "PL" | "CZ" => "uk",
        "US" | "CA" | "MX" | "BR" | "AR" | "CL" => "us",
        _ => return None,
    })
}

/// MMDB-backed resolver (DB-IP Lite country).
pub struct MmdbResolver {
    reader: maxminddb::Reader<Vec<u8>>,
    overrides: HashMap<String, String>,
}

impl MmdbResolver {
    pub fn open(db_path: &str, overrides: HashMap<String, String>) -> Result<Self, String> {
        let reader = maxminddb::Reader::open_readfile(db_path)
            .map_err(|e| format!("cannot open GeoIP database {db_path}: {e}"))?;
        Ok(Self { reader, overrides })
    }
}

impl RegionResolver for MmdbResolver {
    fn region_of(&self, ip: IpAddr) -> Option<String> {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
            v4 => v4,
        };
        let rec: maxminddb::geoip2::Country = self.reader.lookup(ip).ok()?;
        let cc = rec.country?.iso_code?;
        self.overrides
            .get(cc)
            .cloned()
            .or_else(|| default_country_region(cc).map(str::to_owned))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Chosen by the region routing table.
    Region(String),
    /// A region could not be determined or no preferred relay is alive.
    Fallback(String),
    None,
}

pub struct RelaySelector {
    resolver: Box<dyn RegionResolver>,
    relays: Vec<RelayEntry>,
    routes: HashMap<String, Vec<String>>,
    rr: AtomicUsize,
}

fn pair_key(a: &str, b: &str) -> String {
    if a <= b {
        format!("{a}-{b}")
    } else {
        format!("{b}-{a}")
    }
}

impl RelaySelector {
    pub fn new(resolver: Box<dyn RegionResolver>, cfg: &GeoConfig) -> Self {
        let routes = cfg
            .routes
            .iter()
            .filter_map(|(k, v)| {
                let (a, b) = k.split_once('-')?;
                Some((pair_key(a.trim(), b.trim()), v.clone()))
            })
            .collect();
        Self {
            resolver,
            relays: cfg.relay.clone(),
            routes,
            rr: AtomicUsize::new(0),
        }
    }

    /// Builds the selector from a config file; the GeoIP db must be readable.
    pub fn from_config_file(path: &Path) -> Result<Self, String> {
        let cfg = GeoConfig::load(path)?;
        let db = if Path::new(&cfg.db_path).is_absolute() {
            cfg.db_path.clone()
        } else {
            path.parent()
                .unwrap_or_else(|| Path::new("."))
                .join(&cfg.db_path)
                .to_string_lossy()
                .into_owned()
        };
        let resolver = MmdbResolver::open(&db, cfg.countries.clone())?;
        Ok(Self::new(Box::new(resolver), &cfg))
    }

    fn rotate(&self, alive: &[String]) -> Option<String> {
        if alive.is_empty() {
            return None;
        }
        let i = self.rr.fetch_add(1, Ordering::SeqCst) % alive.len();
        Some(alive[i].clone())
    }

    fn relays_in(&self, region: &str, alive: &[String]) -> Vec<String> {
        self.relays
            .iter()
            .filter(|r| r.region == region && alive.contains(&r.addr))
            .map(|r| r.addr.clone())
            .collect()
    }

    /// Picks a relay among `alive` (the list left after health checking).
    pub fn pick(&self, a: IpAddr, b: IpAddr, alive: &[String]) -> Pick {
        if alive.is_empty() {
            return Pick::None;
        }
        let (ra, rb) = (self.resolver.region_of(a), self.resolver.region_of(b));
        if let (Some(ra), Some(rb)) = (ra, rb) {
            let key = pair_key(&ra, &rb);
            let preferred: Vec<String> = match self.routes.get(&key) {
                Some(list) => list.clone(),
                None if ra == rb => vec![ra.clone()],
                None => vec![ra.clone(), rb.clone()],
            };
            for region in preferred {
                let cands = self.relays_in(&region, alive);
                if !cands.is_empty() {
                    let i = self.rr.fetch_add(1, Ordering::SeqCst) % cands.len();
                    return Pick::Region(cands[i].clone());
                }
            }
        }
        self.rotate(alive).map(Pick::Fallback).unwrap_or(Pick::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl RegionResolver for Fake {
        fn region_of(&self, ip: IpAddr) -> Option<String> {
            // 10.<n>.x.x -> region; 10.1 stands for a mainland China client (CN -> hk)
            match ip.to_string().split('.').nth(1)? {
                "1" => Some("hk".into()),
                "3" => Some("us".into()),
                "4" => Some("uk".into()),
                _ => None,
            }
        }
    }

    const CFG: &str = r#"
[[relay]]
addr = "r-hk:21117"
region = "hk"
[[relay]]
addr = "r-us:21117"
region = "us"
[[relay]]
addr = "r-uk:21117"
region = "uk"
[routes]
"hk-hk" = ["hk"]
"hk-us" = ["hk", "us"]
"us-us" = ["us"]
"uk-us" = ["us", "uk"]
"#;

    fn sel() -> RelaySelector {
        RelaySelector::new(Box::new(Fake), &GeoConfig::parse(CFG).unwrap())
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn all() -> Vec<String> {
        ["r-hk:21117", "r-us:21117", "r-uk:21117"].iter().map(|s| s.to_string()).collect()
    }
    fn alive(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn same_region() {
        let s = sel();
        for _ in 0..4 {
            assert_eq!(s.pick(ip("10.1.0.1"), ip("10.1.9.9"), &all()), Pick::Region("r-hk:21117".into()));
            assert_eq!(s.pick(ip("10.3.0.1"), ip("10.3.0.2"), &all()), Pick::Region("r-us:21117".into()));
        }
    }

    #[test]
    fn cross_region_uses_table_order_and_is_unordered() {
        let s = sel();
        assert_eq!(s.pick(ip("10.1.0.1"), ip("10.3.0.1"), &all()), Pick::Region("r-hk:21117".into()));
        assert_eq!(s.pick(ip("10.3.0.1"), ip("10.1.0.1"), &all()), Pick::Region("r-hk:21117".into()));
        // pair without a table entry: try both endpoint regions in order (client first)
        assert_eq!(s.pick(ip("10.4.0.1"), ip("10.3.0.1"), &all()), Pick::Region("r-us:21117".into()));
    }

    #[test]
    fn mainland_china_client_gets_hong_kong_relay() {
        // CN -> hk by the country table; a US server must then be served from hk
        assert_eq!(default_country_region("CN"), Some("hk"));
        let s = sel();
        assert_eq!(s.pick(ip("10.1.0.1"), ip("10.3.0.1"), &all()), Pick::Region("r-hk:21117".into()));
    }

    #[test]
    fn unresolvable_ip_falls_back_to_round_robin_over_alive() {
        let s = sel();
        let alive = all();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..6 {
            match s.pick(ip("192.168.1.2"), ip("10.1.0.1"), &alive) {
                Pick::Fallback(r) => {
                    seen.insert(r);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn dead_relay_falls_back_within_routing_table() {
        let s = sel();
        // hk-us prefers hk then us; hk is down -> us (still a table hit)
        assert_eq!(
            s.pick(ip("10.1.0.1"), ip("10.3.0.1"), &alive(&["r-us:21117", "r-uk:21117"])),
            Pick::Region("r-us:21117".into())
        );
        // every preferred region is down -> fallback among the alive relays only
        assert_eq!(
            s.pick(ip("10.1.0.1"), ip("10.3.0.1"), &alive(&["r-uk:21117"])),
            Pick::Fallback("r-uk:21117".into())
        );
        // nothing alive at all
        assert_eq!(s.pick(ip("10.1.0.1"), ip("10.3.0.1"), &[]), Pick::None);
    }

    #[test]
    fn country_table() {
        assert_eq!(default_country_region("CN"), Some("hk"));
        assert_eq!(default_country_region("HK"), Some("hk"));
        assert_eq!(default_country_region("KR"), Some("kr"));
        assert_eq!(default_country_region("GB"), Some("uk"));
        assert_eq!(default_country_region("US"), Some("us"));
        assert_eq!(default_country_region("ZZ"), None);
    }
}
