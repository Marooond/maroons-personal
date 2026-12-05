//! Network detail on demand: adapter configuration (GetAdaptersAddresses),
//! Wi-Fi (WLAN API) and active connections (GetExtendedTcpTable / UdpTable).

use crate::win::{from_wide_buf, from_wide_ptr};
use mp_core::Reading;
use serde::Serialize;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, GetExtendedTcpTable, GetExtendedUdpTable, IP_ADAPTER_ADDRESSES_LH};

const AF_UNSPEC: u32 = 0;
const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const GAA_FLAG_SKIP_ANYCAST: u32 = 0x2;
const GAA_FLAG_SKIP_MULTICAST: u32 = 0x4;
const GAA_FLAG_INCLUDE_GATEWAYS: u32 = 0x80;
const IP_ADAPTER_DHCP_ENABLED: u32 = 0x4;

/// Reads an IP address from a SOCKADDR pointer (IPv4 or IPv6).
unsafe fn sockaddr_ip(p: *const u8) -> Option<IpAddr> {
    if p.is_null() {
        return None;
    }
    let family = u16::from_ne_bytes([*p, *p.add(1)]);
    match family as u32 {
        AF_INET => {
            let b = std::slice::from_raw_parts(p.add(4), 4);
            Some(IpAddr::V4(Ipv4Addr::new(b[0], b[1], b[2], b[3])))
        }
        AF_INET6 => {
            let mut b = [0u8; 16];
            b.copy_from_slice(std::slice::from_raw_parts(p.add(8), 16));
            Some(IpAddr::V6(Ipv6Addr::from(b)))
        }
        _ => None,
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AdapterDetail {
    pub luid: String,
    pub name: String,
    pub description: String,
    pub kind: &'static str,
    pub mac: String,
    pub connected: bool,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
    pub dhcp: bool,
    pub dhcp_server: Option<String>,
    pub link_speed_bps: u64,
    pub mtu: u32,
}

fn kind(t: u32) -> &'static str {
    match t {
        6 => "ethernet",
        71 => "wifi",
        24 => "loopback",
        131 => "tunnel",
        23 | 243 | 244 => "cellular",
        _ => "other",
    }
}

pub fn adapters() -> anyhow::Result<Vec<AdapterDetail>> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_GATEWAYS;
    let mut size: u32 = 32 * 1024;
    let mut buf: Vec<u64>;
    loop {
        buf = vec![0; size as usize / 8 + 1];
        let rc = unsafe { GetAdaptersAddresses(AF_UNSPEC, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size) };
        if rc == 111 {
            continue; // ERROR_BUFFER_OVERFLOW: size updated
        }
        if rc != 0 {
            anyhow::bail!("GetAdaptersAddresses failed: {rc}");
        }
        break;
    }
    let mut out = Vec::new();
    let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    unsafe {
        while !p.is_null() {
            let a = &*p;
            let t = a.IfType;
            if t != 24 {
                let mut ipv4 = vec![];
                let mut ipv6 = vec![];
                let mut u = a.FirstUnicastAddress;
                while !u.is_null() {
                    if let Some(ip) = sockaddr_ip((*u).Address.lpSockaddr as *const u8) {
                        match ip {
                            IpAddr::V4(v) => ipv4.push(format!("{v}/{}", (*u).OnLinkPrefixLength)),
                            IpAddr::V6(v) => ipv6.push(format!("{v}/{}", (*u).OnLinkPrefixLength)),
                        }
                    }
                    u = (*u).Next;
                }
                let mut gateways = vec![];
                let mut g = a.FirstGatewayAddress;
                while !g.is_null() {
                    if let Some(ip) = sockaddr_ip((*g).Address.lpSockaddr as *const u8) {
                        gateways.push(ip.to_string());
                    }
                    g = (*g).Next;
                }
                let mut dns = vec![];
                let mut d = a.FirstDnsServerAddress;
                while !d.is_null() {
                    if let Some(ip) = sockaddr_ip((*d).Address.lpSockaddr as *const u8) {
                        dns.push(ip.to_string());
                    }
                    d = (*d).Next;
                }
                let mac_len = (a.PhysicalAddressLength as usize).min(8);
                let flags = a.Anonymous2.Flags;
                out.push(AdapterDetail {
                    luid: format!("{:016X}", a.Luid.Value),
                    name: from_wide_ptr(a.FriendlyName),
                    description: from_wide_ptr(a.Description),
                    kind: kind(t),
                    mac: a.PhysicalAddress[..mac_len].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("-"),
                    connected: a.OperStatus == 1,
                    ipv4,
                    ipv6,
                    gateways,
                    dns,
                    dhcp: flags & IP_ADAPTER_DHCP_ENABLED != 0,
                    dhcp_server: sockaddr_ip(a.Dhcpv4Server.lpSockaddr as *const u8).map(|i| i.to_string()),
                    link_speed_bps: a.ReceiveLinkSpeed.max(a.TransmitLinkSpeed),
                    mtu: a.Mtu,
                });
            }
            p = a.Next;
        }
    }
    Ok(out)
}

// ---- Wi-Fi ------------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WifiInfo {
    pub interface: String,
    pub connected: bool,
    pub ssid: Reading<String>,
    pub signal_quality: Option<u32>,
    pub rssi_dbm: Option<i32>,
    pub band: Option<String>,
    pub channel: Option<u32>,
    pub phy: Option<String>,
    pub rx_rate_mbps: Option<f64>,
    pub tx_rate_mbps: Option<f64>,
}

fn phy_name(p: i32) -> &'static str {
    match p {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "802.11n (Wi-Fi 4)",
        8 => "802.11ac (Wi-Fi 5)",
        9 => "802.11ad",
        10 => "802.11ax (Wi-Fi 6/6E)",
        11 => "802.11be (Wi-Fi 7)",
        _ => "Unknown",
    }
}

pub fn band_for_mhz(mhz: u32) -> &'static str {
    match mhz {
        2400..=2500 => "2.4 GHz",
        4900..=5899 => "5 GHz",
        5925..=7125 => "6 GHz",
        _ => "Unknown",
    }
}

pub fn wifi() -> Reading<Vec<WifiInfo>> {
    use windows_sys::Win32::NetworkManagement::WiFi::*;
    const SRC: &str = "WLAN API (wlanapi.dll)";
    unsafe {
        let mut neg = 0u32;
        let mut h: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        let rc = WlanOpenHandle(2, std::ptr::null(), &mut neg, &mut h);
        if rc != 0 {
            return Reading::unavailable(SRC, format!("WLAN service not available ({rc}); this PC may have no Wi-Fi adapter"));
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, std::ptr::null(), &mut list) != 0 || list.is_null() {
            WlanCloseHandle(h, std::ptr::null());
            return Reading::unavailable(SRC, "No Wi-Fi interfaces");
        }
        let n = (*list).dwNumberOfItems as usize;
        let infos = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
        let mut out = Vec::new();
        let mut denied = false;
        for i in infos {
            let connected = i.isState == wlan_interface_state_connected;
            let mut w = WifiInfo {
                interface: from_wide_buf(&i.strInterfaceDescription),
                connected,
                ssid: Reading::unavailable(SRC, "Not connected"),
                signal_quality: None,
                rssi_dbm: None,
                band: None,
                channel: None,
                phy: None,
                rx_rate_mbps: None,
                tx_rate_mbps: None,
            };
            if connected {
                let mut size = 0u32;
                let mut data: *mut c_void = std::ptr::null_mut();
                let rc = WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_current_connection, std::ptr::null(), &mut size, &mut data, std::ptr::null_mut());
                if rc == 0 && !data.is_null() {
                    let c = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    let aa = &c.wlanAssociationAttributes;
                    let len = (aa.dot11Ssid.uSSIDLength as usize).min(32);
                    let ssid = String::from_utf8_lossy(&aa.dot11Ssid.ucSSID[..len]).to_string();
                    w.ssid = if ssid.is_empty() {
                        Reading::permission_required(SRC, "Windows hides the network name unless location access is allowed for desktop apps (Settings → Privacy → Location)")
                    } else {
                        Reading::live(ssid, None, SRC)
                    };
                    w.signal_quality = Some(aa.wlanSignalQuality);
                    w.phy = Some(phy_name(aa.dot11PhyType).to_string());
                    w.rx_rate_mbps = Some(aa.ulRxRate as f64 / 1000.0);
                    w.tx_rate_mbps = Some(aa.ulTxRate as f64 / 1000.0);
                    // Exact band from the connected BSS centre frequency.
                    let mut bss: *mut WLAN_BSS_LIST = std::ptr::null_mut();
                    if WlanGetNetworkBssList(h, &i.InterfaceGuid, &aa.dot11Ssid, aa.dot11BssType, 1, std::ptr::null(), &mut bss) == 0 && !bss.is_null() {
                        let entries = std::slice::from_raw_parts((*bss).wlanBssEntries.as_ptr(), (*bss).dwNumberOfItems as usize);
                        if let Some(e) = entries.iter().find(|e| e.dot11Bssid == aa.dot11Bssid) {
                            let mhz = e.ulChCenterFrequency / 1000;
                            w.band = Some(band_for_mhz(mhz).to_string());
                            w.rssi_dbm = Some(e.lRssi);
                        }
                        WlanFreeMemory(bss.cast());
                    }
                    let mut csize = 0u32;
                    let mut ch: *mut c_void = std::ptr::null_mut();
                    if WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_channel_number, std::ptr::null(), &mut csize, &mut ch, std::ptr::null_mut()) == 0 && !ch.is_null() {
                        w.channel = Some(*(ch as *const u32));
                        WlanFreeMemory(ch);
                    }
                    WlanFreeMemory(data);
                } else if rc == 5 {
                    denied = true;
                    w.ssid = Reading::permission_required(SRC, "Windows requires location access for desktop apps to read Wi-Fi details (Settings → Privacy → Location)");
                } else {
                    w.ssid = Reading::error(SRC, format!("WlanQueryInterface failed ({rc})"));
                }
            }
            out.push(w);
        }
        WlanFreeMemory(list.cast());
        WlanCloseHandle(h, std::ptr::null());
        let r = Reading::live(out, None, SRC);
        if denied {
            r.with_note("Some Wi-Fi details need location permission")
        } else {
            r
        }
    }
}

// ---- connections ----------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub protocol: &'static str,
    pub local: String,
    pub local_port: u16,
    pub remote: Option<String>,
    pub remote_port: Option<u16>,
    pub state: &'static str,
    pub pid: u32,
}

fn tcp_state(s: u32) -> &'static str {
    match s {
        1 => "Closed",
        2 => "Listening",
        3 => "SYN sent",
        4 => "SYN received",
        5 => "Established",
        6 => "FIN wait 1",
        7 => "FIN wait 2",
        8 => "Close wait",
        9 => "Closing",
        10 => "Last ACK",
        11 => "Time wait",
        12 => "Delete TCB",
        _ => "Unknown",
    }
}

fn port(p: u32) -> u16 {
    u16::from_be((p & 0xFFFF) as u16)
}

unsafe fn table(f: impl Fn(*mut c_void, *mut u32) -> u32) -> Option<Vec<u64>> {
    let mut size = 0u32;
    let _ = f(std::ptr::null_mut(), &mut size);
    for _ in 0..4 {
        let mut buf = vec![0u64; size as usize / 8 + 64];
        let mut s = (buf.len() * 8) as u32;
        let rc = f(buf.as_mut_ptr().cast(), &mut s);
        if rc == 0 {
            return Some(buf);
        }
        if rc != 122 {
            return None;
        }
        size = s;
    }
    None
}

pub fn connections() -> anyhow::Result<Vec<Connection>> {
    let mut out = Vec::new();
    unsafe {
        // TCP IPv4: MIB_TCPTABLE_OWNER_PID { n, [ {state, laddr, lport, raddr, rport, pid} ] }
        if let Some(b) = table(|p, s| GetExtendedTcpTable(p, s, 0, AF_INET, 5, 0)) {
            let base = b.as_ptr() as *const u32;
            let n = *base as usize;
            for i in 0..n {
                let r = base.add(1 + i * 6);
                let raddr = *r.add(3);
                out.push(Connection {
                    protocol: "TCP",
                    local: Ipv4Addr::from((*r.add(1)).to_ne_bytes()).to_string(),
                    local_port: port(*r.add(2)),
                    remote: (raddr != 0).then(|| Ipv4Addr::from(raddr.to_ne_bytes()).to_string()),
                    remote_port: (raddr != 0).then(|| port(*r.add(4))),
                    state: tcp_state(*r),
                    pid: *r.add(5),
                });
            }
        }
        // TCP IPv6: { laddr[16], lscope, lport, raddr[16], rscope, rport, state, pid } = 56 bytes
        if let Some(b) = table(|p, s| GetExtendedTcpTable(p, s, 0, AF_INET6, 5, 0)) {
            let base = b.as_ptr() as *const u8;
            let n = *(base as *const u32) as usize;
            for i in 0..n {
                let r = base.add(4 + i * 56);
                let mut la = [0u8; 16];
                la.copy_from_slice(std::slice::from_raw_parts(r, 16));
                let mut ra = [0u8; 16];
                ra.copy_from_slice(std::slice::from_raw_parts(r.add(24), 16));
                let rd = |o: usize| *(r.add(o) as *const u32);
                let remote = Ipv6Addr::from(ra);
                out.push(Connection {
                    protocol: "TCP",
                    local: Ipv6Addr::from(la).to_string(),
                    local_port: port(rd(20)),
                    remote: (!remote.is_unspecified()).then(|| remote.to_string()),
                    remote_port: (!remote.is_unspecified()).then(|| port(rd(44))),
                    state: tcp_state(rd(48)),
                    pid: rd(52),
                });
            }
        }
        // UDP IPv4: { laddr, lport, pid }
        if let Some(b) = table(|p, s| GetExtendedUdpTable(p, s, 0, AF_INET, 1, 0)) {
            let base = b.as_ptr() as *const u32;
            let n = *base as usize;
            for i in 0..n {
                let r = base.add(1 + i * 3);
                out.push(Connection {
                    protocol: "UDP",
                    local: Ipv4Addr::from((*r).to_ne_bytes()).to_string(),
                    local_port: port(*r.add(1)),
                    remote: None,
                    remote_port: None,
                    state: "—",
                    pid: *r.add(2),
                });
            }
        }
        // UDP IPv6: { laddr[16], lscope, lport, pid } = 28 bytes
        if let Some(b) = table(|p, s| GetExtendedUdpTable(p, s, 0, AF_INET6, 1, 0)) {
            let base = b.as_ptr() as *const u8;
            let n = *(base as *const u32) as usize;
            for i in 0..n {
                let r = base.add(4 + i * 28);
                let mut la = [0u8; 16];
                la.copy_from_slice(std::slice::from_raw_parts(r, 16));
                out.push(Connection {
                    protocol: "UDP",
                    local: Ipv6Addr::from(la).to_string(),
                    local_port: port(*(r.add(20) as *const u32)),
                    remote: None,
                    remote_port: None,
                    state: "—",
                    pid: *(r.add(24) as *const u32),
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands() {
        assert_eq!(band_for_mhz(2437), "2.4 GHz");
        assert_eq!(band_for_mhz(5180), "5 GHz");
        assert_eq!(band_for_mhz(5955), "6 GHz");
    }

    #[test]
    fn lists_adapters_and_sees_our_own_listener() {
        let a = adapters().unwrap();
        assert!(!a.is_empty());
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        let c = connections().unwrap();
        let mine = c.iter().find(|c| c.protocol == "TCP" && c.local_port == p && c.state == "Listening").expect("our listener");
        assert_eq!(mine.pid, std::process::id());
        assert_eq!(mine.local, "127.0.0.1");
    }
}
