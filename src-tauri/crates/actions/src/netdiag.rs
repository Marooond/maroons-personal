//! Network diagnostics Maroon starts on purpose: ICMP ping (IcmpSendEcho, no
//! admin needed), DNS timing (system resolver), TCP connect, and traceroute.
//! These are the only network calls the app makes outside an enabled AI provider.

use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use windows_sys::Win32::NetworkManagement::IpHelper::{IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_OPTION_INFORMATION};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResult {
    pub target: String,
    pub address: Option<String>,
    pub sent: u32,
    pub received: u32,
    pub loss_percent: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    /// Mean absolute difference between consecutive round trips.
    pub jitter_ms: Option<f64>,
    pub error: Option<String>,
}

fn status_text(s: u32) -> &'static str {
    match s {
        0 => "success",
        11002 => "destination network unreachable",
        11003 => "destination host unreachable",
        11010 => "request timed out",
        11013 => "TTL expired in transit",
        11050 => "general failure",
        _ => "no reply",
    }
}

pub fn resolve_v4(host: &str) -> Result<Ipv4Addr, String> {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(ip);
    }
    let addrs = (host, 0).to_socket_addrs().map_err(|e| format!("could not resolve {host}: {e}"))?;
    addrs
        .filter_map(|a| match a.ip() {
            IpAddr::V4(v) => Some(v),
            _ => None,
        })
        .next()
        .ok_or_else(|| format!("{host} has no IPv4 address (ping and traceroute use IPv4)"))
}

struct Icmp(windows_sys::Win32::Foundation::HANDLE);
impl Drop for Icmp {
    fn drop(&mut self) {
        unsafe { IcmpCloseHandle(self.0) };
    }
}

/// One echo with an optional TTL; returns (status, rtt ms, replying address).
fn echo(h: &Icmp, ip: Ipv4Addr, ttl: Option<u8>, timeout_ms: u32) -> (u32, u32, Option<Ipv4Addr>) {
    let data = *b"MaroonsPersonalDiag";
    let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 64];
    let mut opts: IP_OPTION_INFORMATION = unsafe { std::mem::zeroed() };
    let popts = match ttl {
        Some(t) => {
            opts.Ttl = t;
            &opts as *const IP_OPTION_INFORMATION
        }
        None => std::ptr::null(),
    };
    let dest = u32::from_ne_bytes(ip.octets());
    let n = unsafe { IcmpSendEcho(h.0, dest, data.as_ptr().cast(), data.len() as u16, popts, reply.as_mut_ptr().cast(), reply.len() as u32, timeout_ms) };
    let r = unsafe { &*(reply.as_ptr() as *const ICMP_ECHO_REPLY) };
    if n == 0 && r.Status == 0 {
        return (11010, 0, None);
    }
    (r.Status, r.RoundTripTime, Some(Ipv4Addr::from(r.Address.to_ne_bytes())))
}

pub fn ping(target: &str, count: u32, timeout_ms: u32) -> PingResult {
    let mut res = PingResult { target: target.into(), address: None, sent: 0, received: 0, loss_percent: 100.0, min_ms: None, avg_ms: None, max_ms: None, jitter_ms: None, error: None };
    let ip = match resolve_v4(target) {
        Ok(ip) => ip,
        Err(e) => {
            res.error = Some(e);
            return res;
        }
    };
    res.address = Some(ip.to_string());
    let h = unsafe { IcmpCreateFile() };
    if h as isize == -1 {
        res.error = Some("IcmpCreateFile failed".into());
        return res;
    }
    let h = Icmp(h);
    let mut rtts = Vec::new();
    let mut last_err = None;
    for i in 0..count {
        res.sent += 1;
        let (st, rtt, _) = echo(&h, ip, None, timeout_ms);
        if st == 0 {
            rtts.push(rtt as f64);
        } else {
            last_err = Some(status_text(st).to_string());
        }
        if i + 1 < count {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    res.received = rtts.len() as u32;
    res.loss_percent = (res.sent - res.received) as f64 / res.sent.max(1) as f64 * 100.0;
    if !rtts.is_empty() {
        res.min_ms = rtts.iter().copied().reduce(f64::min);
        res.max_ms = rtts.iter().copied().reduce(f64::max);
        res.avg_ms = Some(rtts.iter().sum::<f64>() / rtts.len() as f64);
        if rtts.len() > 1 {
            res.jitter_ms = Some(rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (rtts.len() - 1) as f64);
        }
    }
    if res.received == 0 {
        res.error = last_err.or(Some("no replies".into()));
    }
    res
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hop {
    pub ttl: u8,
    pub address: Option<String>,
    pub rtt_ms: Option<u32>,
    pub status: String,
}

pub fn traceroute(target: &str, max_hops: u8, timeout_ms: u32) -> Result<(String, Vec<Hop>), String> {
    let ip = resolve_v4(target)?;
    let h = unsafe { IcmpCreateFile() };
    if h as isize == -1 {
        return Err("IcmpCreateFile failed".into());
    }
    let h = Icmp(h);
    let mut hops = Vec::new();
    for ttl in 1..=max_hops.min(64) {
        let (st, rtt, addr) = echo(&h, ip, Some(ttl), timeout_ms);
        let done = st == 0;
        hops.push(Hop {
            ttl,
            address: addr.filter(|a| !a.is_unspecified()).map(|a| a.to_string()),
            rtt_ms: (st == 0 || st == 11013).then_some(rtt),
            status: status_text(st).into(),
        });
        if done {
            break;
        }
    }
    Ok((ip.to_string(), hops))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsResult {
    pub host: String,
    pub addresses: Vec<String>,
    pub ms: f64,
    pub error: Option<String>,
}

pub fn dns(host: &str) -> DnsResult {
    let t = Instant::now();
    match (host, 0).to_socket_addrs() {
        Ok(a) => {
            let mut addresses: Vec<String> = a.map(|x| x.ip().to_string()).collect();
            addresses.dedup();
            DnsResult { host: host.into(), addresses, ms: t.elapsed().as_secs_f64() * 1000.0, error: None }
        }
        Err(e) => DnsResult { host: host.into(), addresses: vec![], ms: t.elapsed().as_secs_f64() * 1000.0, error: Some(e.to_string()) },
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpResult {
    pub target: String,
    pub port: u16,
    pub ok: bool,
    pub ms: Option<f64>,
    pub error: Option<String>,
}

pub fn tcp(host: &str, port: u16, timeout_ms: u64) -> TcpResult {
    let addr: Option<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(mut a) => a.next(),
        Err(e) => return TcpResult { target: host.into(), port, ok: false, ms: None, error: Some(format!("could not resolve: {e}")) },
    };
    let Some(addr) = addr else {
        return TcpResult { target: host.into(), port, ok: false, ms: None, error: Some("no address".into()) };
    };
    let t = Instant::now();
    match TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)) {
        Ok(_) => TcpResult { target: host.into(), port, ok: true, ms: Some(t.elapsed().as_secs_f64() * 1000.0), error: None },
        Err(e) => TcpResult { target: host.into(), port, ok: false, ms: None, error: Some(e.to_string()) },
    }
}

/// Host names and IPv4 literals only (no URLs, spaces or shell characters).
pub fn valid_host(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_loopback() {
        let r = ping("127.0.0.1", 3, 1000);
        assert_eq!(r.received, 3, "{r:?}");
        assert_eq!(r.loss_percent, 0.0);
        assert!(r.jitter_ms.is_some());
    }

    #[test]
    fn tcp_to_local_listener_and_closed_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        assert!(tcp("127.0.0.1", p, 1000).ok);
        drop(l);
        assert!(!tcp("127.0.0.1", p, 500).ok);
    }

    #[test]
    fn host_validation() {
        assert!(valid_host("1.1.1.1"));
        assert!(valid_host("example.com"));
        assert!(!valid_host("example.com; rm -rf"));
        assert!(!valid_host("http://x"));
        assert!(!valid_host(""));
    }

    #[test]
    fn traceroute_to_loopback_is_one_hop() {
        let (_, hops) = traceroute("127.0.0.1", 5, 500).unwrap();
        assert_eq!(hops.len(), 1);
        assert_eq!(hops[0].status, "success");
    }
}
