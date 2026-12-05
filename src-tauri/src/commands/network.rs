//! Network Centre: adapter details, Wi-Fi, connections, diagnostics and bandwidth history.

use super::internal;
use crate::state::AppState;
use mp_actions::netdiag;
use mp_collectors::netinfo;
use mp_core::AppError;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;

#[tauri::command]
pub async fn get_network_details() -> Result<Value, AppError> {
    tauri::async_runtime::spawn_blocking(|| {
        let adapters = netinfo::adapters().map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(json!({ "adapters": adapters, "wifi": netinfo::wifi() }))
    })
    .await
    .map_err(internal)?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnRow {
    #[serde(flatten)]
    c: netinfo::Connection,
    process: Option<String>,
}

#[tauri::command]
pub async fn get_connections() -> Result<Vec<ConnRow>, AppError> {
    tauri::async_runtime::spawn_blocking(|| {
        let names: HashMap<u32, String> = mp_collectors::process::snapshot().map(|s| s.into_iter().map(|p| (p.pid, p.name)).collect()).unwrap_or_default();
        let conns = netinfo::connections().map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(conns.into_iter().map(|c| ConnRow { process: names.get(&c.pid).cloned(), c }).collect())
    })
    .await
    .map_err(internal)?
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    name: String,
    ok: Option<bool>,
    detail: String,
    explanation: Option<String>,
}

fn step(name: &str, ok: bool, detail: String, explanation: Option<&str>) -> Step {
    Step { name: name.into(), ok: Some(ok), detail, explanation: (!ok).then(|| explanation.unwrap_or("").to_string()) }
}

/// Runs the checks in order and names the first failure point.
#[tauri::command]
pub fn start_diagnostics(app: tauri::AppHandle, state: S, host: String) -> Result<String, AppError> {
    let host = host.trim().to_string();
    if !netdiag::valid_host(&host) {
        return Err(AppError::Invalid("Enter a host name like example.com or an IPv4 address".into()));
    }
    let steps: Arc<Mutex<Vec<Step>>> = Arc::new(Mutex::new(Vec::new()));
    let s2 = steps.clone();
    Ok(state.jobs.spawn(
        app,
        "diagnostics",
        move || json!({ "steps": *s2.lock() }),
        move |_cancel| {
            let push = |s: Step| steps.lock().push(s);
            let adapters = netinfo::adapters().unwrap_or_default();
            let up: Vec<_> = adapters.iter().filter(|a| a.connected && (a.kind == "wifi" || a.kind == "ethernet" || a.kind == "cellular")).collect();
            push(step(
                "Network adapter connected",
                !up.is_empty(),
                if up.is_empty() { "No Wi-Fi, Ethernet or cellular adapter is connected".into() } else { up.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ") },
                Some("Wi-Fi may be off, out of range, or the network cable unplugged. Check the network icon in the taskbar."),
            ));
            // Prefer the adapter that routes to the internet (has a gateway) over
            // virtual host-only adapters (VirtualBox, Hyper-V) that only have an address.
            let mut with_ip: Vec<_> = up.iter().filter(|a| a.ipv4.iter().any(|ip| !ip.starts_with("169.254."))).collect();
            with_ip.sort_by_key(|a| a.gateways.is_empty());
            if !up.is_empty() {
                push(step(
                    "IP address",
                    !with_ip.is_empty(),
                    with_ip.first().map(|a| format!("{}: {}", a.name, a.ipv4.join(", "))).unwrap_or_else(|| "Only a self-assigned 169.254.x.x address".into()),
                    Some("The adapter did not get an address from the router (DHCP). Restarting the router or reconnecting usually fixes it."),
                ));
            }
            let gw = with_ip.iter().flat_map(|a| a.gateways.iter()).find(|g| g.parse::<std::net::Ipv4Addr>().is_ok()).cloned();
            match &gw {
                Some(g) => {
                    let p = netdiag::ping(g, 4, 1000);
                    push(step(
                        "Router (default gateway)",
                        p.received > 0,
                        format!("{g}: {} of {} replies{}", p.received, p.sent, p.avg_ms.map(|a| format!(", {a:.0} ms average")).unwrap_or_default()),
                        Some("Your PC is connected but the router does not answer. Weak Wi-Fi, a router problem, or the router blocks ping (some do)."),
                    ));
                }
                None if !with_ip.is_empty() => push(step("Router (default gateway)", false, "No IPv4 default gateway configured".into(), Some("Without a gateway this PC can only reach its local network."))),
                None => {}
            }
            let p = netdiag::ping("1.1.1.1", 4, 1500);
            push(step(
                "Internet (ping 1.1.1.1)",
                p.received > 0,
                format!(
                    "{} of {} replies{}{}",
                    p.received,
                    p.sent,
                    p.avg_ms.map(|a| format!(", {a:.0} ms average")).unwrap_or_default(),
                    p.jitter_ms.map(|j| format!(", jitter {j:.1} ms")).unwrap_or_default()
                ),
                Some("The router answers but the internet does not. Likely a modem/ISP outage, or a firewall blocking ping."),
            ));
            let is_ip = host.parse::<std::net::Ipv4Addr>().is_ok();
            if !is_ip {
                let d = netdiag::dns(&host);
                let servers: Vec<String> = with_ip.iter().flat_map(|a| a.dns.clone()).collect();
                push(step(
                    "DNS (name lookup)",
                    d.error.is_none() && !d.addresses.is_empty(),
                    match &d.error {
                        None => format!("{host} → {} in {:.0} ms (may be cached)", d.addresses.first().cloned().unwrap_or_default(), d.ms),
                        Some(e) => format!("{host}: {e}"),
                    },
                    Some(&format!("The internet works but names do not resolve. Your DNS servers ({}) may be down; try another DNS server.", servers.join(", "))),
                ));
            }
            let t = netdiag::tcp(&host, 443, 3000);
            push(step(
                "Web connection (TCP 443)",
                t.ok,
                match (t.ok, t.ms, &t.error) {
                    (true, Some(ms), _) => format!("Connected to {host}:443 in {ms:.0} ms"),
                    (_, _, Some(e)) => e.clone(),
                    _ => "failed".into(),
                },
                Some("Name lookup works but a connection could not be made. A firewall, proxy or VPN may be blocking it, or the site is down."),
            ));
            let all = steps.lock().clone();
            let failure = all.iter().find(|s| s.ok == Some(false)).map(|s| s.name.clone());
            Ok(json!({ "steps": all, "failurePoint": failure, "host": host }))
        },
    ))
}

#[tauri::command]
pub fn start_ping(app: tauri::AppHandle, state: S, host: String, count: u32) -> Result<String, AppError> {
    if !netdiag::valid_host(&host) {
        return Err(AppError::Invalid("invalid host".into()));
    }
    let count = count.clamp(1, 50);
    Ok(state.jobs.spawn(app, "ping", || Value::Null, move |_| serde_json::to_value(netdiag::ping(&host, count, 2000)).map_err(|e| e.to_string())))
}

#[tauri::command]
pub fn start_traceroute(app: tauri::AppHandle, state: S, host: String) -> Result<String, AppError> {
    if !netdiag::valid_host(&host) {
        return Err(AppError::Invalid("invalid host".into()));
    }
    Ok(state.jobs.spawn(app, "traceroute", || Value::Null, move |_| {
        let (ip, hops) = netdiag::traceroute(&host, 30, 1500)?;
        Ok(json!({ "host": host, "address": ip, "hops": hops }))
    }))
}

/// Bytes per adapter per hour (last 24 h) and per day (last 30 days), integrated
/// from recorded throughput. Only time while the app was running is counted.
#[tauri::command]
pub fn get_bandwidth_totals(state: S) -> Result<Value, AppError> {
    bandwidth(&state)
}

pub fn bandwidth(state: &AppState) -> Result<Value, AppError> {
    let now = mp_core::now_ms();
    let keys = state.store.metric_keys().map_err(internal)?;
    let mut luids: Vec<String> = keys.iter().filter_map(|k| k.strip_prefix("network.adapter.")?.strip_suffix(".rx").map(str::to_string)).collect();
    luids.sort();
    luids.dedup();
    let names: HashMap<String, String> = state
        .latest
        .read()
        .get("network")
        .and_then(|n| n.get("adapters"))
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| Some((x["luid"].as_str()?.to_string(), x["alias"].as_str()?.to_string()))).collect())
        .unwrap_or_default();
    let mut out = Vec::new();
    for l in luids {
        let mut hourly: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
        let mut daily: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
        for (dir, idx) in [("rx", 0), ("tx", 1)] {
            let key = format!("network.adapter.{l}.{dir}");
            for p in state.store.read_points(mp_store::Tier::S5, &key, now - 86_400_000, now).map_err(internal)? {
                let e = hourly.entry(p.ts / 3_600_000 * 3_600_000).or_default();
                let v = p.avg * 5.0;
                if idx == 0 { e.0 += v } else { e.1 += v }
            }
            for p in state.store.read_points(mp_store::Tier::M1, &key, now - 30 * 86_400_000, now).map_err(internal)? {
                let e = daily.entry(p.ts / 86_400_000 * 86_400_000).or_default();
                let v = p.avg * 60.0;
                if idx == 0 { e.0 += v } else { e.1 += v }
            }
        }
        out.push(json!({
            "luid": l,
            "name": names.get(&l).cloned().unwrap_or_else(|| format!("Adapter {l}")),
            "hourly": hourly.into_iter().map(|(t, (r, x))| json!([t, r, x])).collect::<Vec<_>>(),
            "daily": daily.into_iter().map(|(t, (r, x))| json!([t, r, x])).collect::<Vec<_>>(),
        }));
    }
    Ok(json!({ "adapters": out, "note": "Totals are integrated from throughput recorded while Maroon's Personal was running." }))
}
