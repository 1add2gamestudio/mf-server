//! Minimal /healthz and Prometheus /metrics endpoint (mf-server addition).
//!
//! No extra dependencies: a tiny HTTP/1.1 responder on a plain tokio listener.
//! Defaults: bind 127.0.0.1, port from METRICS_PORT (hbbs 29115, hbbr 29117);
//! METRICS_PORT=0 disables it. METRICS_BIND changes the address.

use hbb_common::{
    log,
    tokio::{
        self,
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    },
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    sync::Mutex,
};

pub const HBBS_DEFAULT_PORT: u16 = 29115;
pub const HBBR_DEFAULT_PORT: u16 = 29117;

/// A counter or gauge.
pub struct Metric(AtomicU64);
impl Metric {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    pub fn inc(&self) {
        self.add(1)
    }
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }
    pub fn set(&self, n: u64) {
        self.0.store(n, Ordering::Relaxed);
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

// hbbs
pub static ONLINE_DEVICES: Metric = Metric::new();
pub static RELAYS_CONFIGURED: Metric = Metric::new();
pub static RELAYS_ALIVE: Metric = Metric::new();
pub static RELAY_SELECT_REGION: Metric = Metric::new();
pub static RELAY_SELECT_FALLBACK: Metric = Metric::new();
pub static RELAY_SELECT_ROUND_ROBIN: Metric = Metric::new();
pub static RELAY_SELECT_SINGLE: Metric = Metric::new();
pub static RELAY_SELECT_NONE: Metric = Metric::new();
static RELAY_SELECTED: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());
// hbbr
pub static RELAY_ACTIVE: Metric = Metric::new();
pub static RELAY_WAITING: Metric = Metric::new();
pub static RELAY_PAIRED_TOTAL: Metric = Metric::new();
pub static RELAY_BYTES_TOTAL: Metric = Metric::new();
pub static RELAY_AUTH_FAILED_TOTAL: Metric = Metric::new();

/// Counts which relay address hbbs handed out.
pub fn record_relay_selected(addr: &str) {
    if let Ok(mut m) = RELAY_SELECTED.lock() {
        *m.entry(addr.to_owned()).or_insert(0) += 1;
    }
}

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn line(out: &mut String, name: &str, kind: &str, help: &str, v: u64) {
    out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} {kind}\n{name} {v}\n"));
}

pub fn render(component: &str) -> String {
    let mut o = String::new();
    o.push_str(&format!(
        "# HELP mf_build_info Build information\n# TYPE mf_build_info gauge\nmf_build_info{{component=\"{component}\",version=\"{}\"}} 1\n",
        crate::version::VERSION
    ));
    if component == "hbbs" {
        line(&mut o, "mf_hbbs_online_devices", "gauge", "Devices that registered in the last 30s", ONLINE_DEVICES.get());
        line(&mut o, "mf_hbbs_relays_configured", "gauge", "Relays in the -r list", RELAYS_CONFIGURED.get());
        line(&mut o, "mf_hbbs_relays_alive", "gauge", "Relays that passed the last health check", RELAYS_ALIVE.get());
        o.push_str("# HELP mf_hbbs_relay_select_total Relay selections by mode\n# TYPE mf_hbbs_relay_select_total counter\n");
        for (mode, m) in [
            ("region", &RELAY_SELECT_REGION),
            ("fallback", &RELAY_SELECT_FALLBACK),
            ("round_robin", &RELAY_SELECT_ROUND_ROBIN),
            ("single", &RELAY_SELECT_SINGLE),
            ("none", &RELAY_SELECT_NONE),
        ] {
            o.push_str(&format!("mf_hbbs_relay_select_total{{mode=\"{mode}\"}} {}\n", m.get()));
        }
        o.push_str("# HELP mf_hbbs_relay_selected_total Relay selections by relay address\n# TYPE mf_hbbs_relay_selected_total counter\n");
        if let Ok(m) = RELAY_SELECTED.lock() {
            for (k, v) in m.iter() {
                o.push_str(&format!("mf_hbbs_relay_selected_total{{relay=\"{}\"}} {v}\n", escape(k)));
            }
        }
    } else {
        line(&mut o, "mf_hbbr_active_sessions", "gauge", "Currently relayed sessions", RELAY_ACTIVE.get());
        line(&mut o, "mf_hbbr_waiting_connections", "gauge", "Connections waiting for their pair", RELAY_WAITING.get());
        line(&mut o, "mf_hbbr_paired_total", "counter", "Sessions paired since start", RELAY_PAIRED_TOTAL.get());
        line(&mut o, "mf_hbbr_bytes_total", "counter", "Bytes relayed (both directions)", RELAY_BYTES_TOTAL.get());
        line(&mut o, "mf_hbbr_auth_failed_total", "counter", "Relay requests rejected for a wrong key", RELAY_AUTH_FAILED_TOTAL.get());
    }
    o
}

/// Returns (status line, content type, body) for a request path.
pub fn respond(component: &str, method: &str, path: &str) -> (&'static str, &'static str, String) {
    if method != "GET" && method != "HEAD" {
        return ("405 Method Not Allowed", "text/plain", "method not allowed\n".into());
    }
    match path.split('?').next().unwrap_or("") {
        "/healthz" => ("200 OK", "text/plain", "ok\n".into()),
        "/metrics" => ("200 OK", "text/plain; version=0.0.4", render(component)),
        _ => ("404 Not Found", "text/plain", "not found\n".into()),
    }
}

/// Starts the endpoint; a no-op when disabled with METRICS_PORT=0.
/// A bind failure is logged, not fatal, so monitoring cannot take the service down.
pub async fn start(component: &'static str, default_port: u16) {
    let port = crate::common::get_arg("METRICS_PORT")
        .parse::<u16>()
        .unwrap_or(default_port);
    if port == 0 {
        log::info!("metrics endpoint disabled");
        return;
    }
    let bind = {
        let b = crate::common::get_arg("METRICS_BIND");
        if b.is_empty() { "127.0.0.1".to_owned() } else { b }
    };
    let listener = match TcpListener::bind(format!("{bind}:{port}")).await {
        Ok(l) => l,
        Err(e) => {
            log::error!("metrics endpoint cannot bind {bind}:{port}: {e}");
            return;
        }
    };
    log::info!("{component} metrics/healthz on http://{bind}:{port}");
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { continue };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = match tokio::time::timeout(std::time::Duration::from_secs(3), s.read(&mut buf)).await {
                    Ok(Ok(n)) => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let mut it = req.lines().next().unwrap_or("").split(' ');
                let (method, path) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                let (status, ct, body) = respond(component, method, path);
                let body = if method == "HEAD" { String::new() } else { body };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthz_and_metrics() {
        assert_eq!(respond("hbbs", "GET", "/healthz").0, "200 OK");
        assert_eq!(respond("hbbs", "GET", "/nope").0, "404 Not Found");
        assert_eq!(respond("hbbs", "POST", "/metrics").0, "405 Method Not Allowed");
        ONLINE_DEVICES.set(7);
        record_relay_selected("r:21117");
        let body = respond("hbbs", "GET", "/metrics").2;
        assert!(body.contains("mf_hbbs_online_devices 7"));
        assert!(body.contains("mf_hbbs_relay_selected_total{relay=\"r:21117\"}"));
        assert!(body.contains("mf_hbbs_relay_select_total{mode=\"region\"}"));
        let r = respond("hbbr", "GET", "/metrics").2;
        assert!(r.contains("mf_hbbr_bytes_total"));
    }

    #[hbb_common::tokio::test]
    async fn serves_over_tcp_on_loopback() {
        std::env::set_var("METRICS-PORT", "29991");
        start("hbbr", 0).await;
        let mut c = tokio::net::TcpStream::connect("127.0.0.1:29991").await.unwrap();
        c.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200 OK"), "{out}");
        assert!(out.ends_with("ok\n"));
    }
}
