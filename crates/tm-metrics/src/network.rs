use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use tm_core::AdapterInfo;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, GetIfTable2,
    IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_TUNNEL: u32 = 131;
const AUTO_SELECT_FAILOVER_MS: u64 = 30_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdapterSelectionMode {
    Single(String),
    AutoSelect,
    SelectAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawAdapterSnapshot {
    pub luid: u64,
    pub index: u32,
    /// Stable adapter identifier (GUID name or alias/description fallback).
    pub name: String,
    pub description: String,
    pub friendly_name: String,
    pub ipv4_addresses: Vec<String>,
    pub ipv6_addresses: Vec<String>,
    pub gateways: Vec<String>,
    pub mac_address: String,
    pub link_speed_bps: u64,
    pub interface_type: u32,
    pub is_up: bool,
    pub is_hardware: bool,
    pub is_loopback: bool,
    pub is_filter: bool,
    pub bytes_recv_total: u64,
    pub bytes_sent_total: u64,
}

impl RawAdapterSnapshot {
    pub fn to_adapter_info(&self) -> AdapterInfo {
        AdapterInfo {
            name: self.name.clone(),
            description: self.description.clone(),
            friendly_name: self.friendly_name.clone(),
            ipv4_addresses: self.ipv4_addresses.clone(),
            ipv6_addresses: self.ipv6_addresses.clone(),
            mac_address: self.mac_address.clone(),
            link_speed_bps: self.link_speed_bps,
            is_up: self.is_up,
            is_hardware: self.is_hardware,
            is_loopback: self.is_loopback,
            bytes_sent_total: self.bytes_sent_total,
            bytes_recv_total: self.bytes_recv_total,
        }
    }

    pub fn is_active_hardware(&self) -> bool {
        self.is_hardware && self.is_up && !self.is_loopback && !self.is_filter
    }

    pub fn matches_filter(&self, show_all_interface: bool) -> bool {
        if show_all_interface {
            return true;
        }
        if self.is_loopback || self.is_filter || self.interface_type == IF_TYPE_TUNNEL {
            return false;
        }
        if self.is_hardware {
            return true;
        }
        // Exclude software-virtual duplicates without IP configuration when show_all_interface is false.
        !self.ipv4_addresses.is_empty() || !self.ipv6_addresses.is_empty()
    }

    pub fn matches_name(&self, target: &str) -> bool {
        if target.is_empty() {
            return false;
        }
        self.description.eq_ignore_ascii_case(target)
            || self.name.eq_ignore_ascii_case(target)
            || self.friendly_name.eq_ignore_ascii_case(target)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AdapterConnectionDetail {
    pub info: AdapterInfo,
    pub luid: u64,
    pub interface_type: u32,
    pub gateways: Vec<String>,
    pub up_speed_bps: u64,
    pub down_speed_bps: u64,
    pub bytes_sent_session: u64,
    pub bytes_recv_session: u64,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkSample {
    pub up_speed_bps: u64,
    pub down_speed_bps: u64,
    pub delta_up_bytes: u64,
    pub delta_down_bytes: u64,
    pub active_adapter_name: Option<String>,
    pub adapters: Vec<AdapterInfo>,
    pub connection_details: Vec<AdapterConnectionDetail>,
}

#[derive(Copy, Clone, Debug)]
struct PrevCounterState {
    in_octets: u64,
    out_octets: u64,
    was_up: bool,
    session_recv: u64,
    session_sent: u64,
    uptime_ms: u64,
}

pub struct NetworkTracker {
    prev_by_luid: HashMap<u64, PrevCounterState>,
    selected_luid: Option<u64>,
    zero_traffic_ms: u64,
    last_mode: Option<AdapterSelectionMode>,
}

impl NetworkTracker {
    pub fn new() -> Self {
        Self {
            prev_by_luid: HashMap::new(),
            selected_luid: None,
            zero_traffic_ms: 0,
            last_mode: None,
        }
    }

    pub fn update(
        &mut self,
        raw_adapters: &[RawAdapterSnapshot],
        mode: &AdapterSelectionMode,
        show_all_interface: bool,
        elapsed_ms: u64,
    ) -> NetworkSample {
        self.update_with_hidden(raw_adapters, mode, show_all_interface, &[], elapsed_ms)
    }

    pub fn update_with_hidden(
        &mut self,
        raw_adapters: &[RawAdapterSnapshot],
        mode: &AdapterSelectionMode,
        show_all_interface: bool,
        hidden_connections: &[String],
        elapsed_ms: u64,
    ) -> NetworkSample {
        let elapsed_ms_safe = elapsed_ms.max(1);

        let mode_changed = self.last_mode.as_ref() != Some(mode);
        if mode_changed {
            self.last_mode = Some(mode.clone());
            self.zero_traffic_ms = 0;
            if matches!(mode, AdapterSelectionMode::Single(_)) {
                self.selected_luid = None;
            }
        }

        // Compute per-adapter deltas safely (ignoring newly appeared or counter-reset adapters).
        let mut current_luids = HashSet::with_capacity(raw_adapters.len());
        let mut per_adapter_deltas: HashMap<u64, (u64, u64)> =
            HashMap::with_capacity(raw_adapters.len());

        for adapter in raw_adapters {
            current_luids.insert(adapter.luid);
            let (d_in, d_out, prev_session_in, prev_session_out, prev_uptime_ms) =
                if let Some(prev) = self.prev_by_luid.get(&adapter.luid) {
                    let (d_in, d_out) = if prev.was_up && adapter.is_up {
                        let d_in = if adapter.bytes_recv_total >= prev.in_octets {
                            adapter.bytes_recv_total - prev.in_octets
                        } else {
                            0
                        };
                        let d_out = if adapter.bytes_sent_total >= prev.out_octets {
                            adapter.bytes_sent_total - prev.out_octets
                        } else {
                            0
                        };
                        (d_in, d_out)
                    } else {
                        (0, 0)
                    };
                    (
                        d_in,
                        d_out,
                        prev.session_recv.saturating_add(d_in),
                        prev.session_sent.saturating_add(d_out),
                        if adapter.is_up {
                            prev.uptime_ms.saturating_add(elapsed_ms)
                        } else {
                            0
                        },
                    )
                } else {
                    (0, 0, 0, 0, 0)
                };

            per_adapter_deltas.insert(adapter.luid, (d_in, d_out));
            self.prev_by_luid.insert(
                adapter.luid,
                PrevCounterState {
                    in_octets: adapter.bytes_recv_total,
                    out_octets: adapter.bytes_sent_total,
                    was_up: adapter.is_up,
                    session_recv: prev_session_in,
                    session_sent: prev_session_out,
                    uptime_ms: prev_uptime_ms,
                },
            );
        }

        // Drop disappeared adapters so re-appearing ones don't produce stale deltas.
        self.prev_by_luid
            .retain(|luid, _| current_luids.contains(luid));

        // Build filtered adapter list for presentation and selection (`TrafficMonitorDlg.cpp:413-436`).
        let filtered = filter_visible_adapters(raw_adapters, show_all_interface, hidden_connections);

        let mut delta_down_bytes = 0u64;
        let mut delta_up_bytes = 0u64;
        let mut active_adapter_name = None;

        match mode {
            AdapterSelectionMode::SelectAll => {
                // Sum deltas across all visible active hardware interfaces (`HardwareInterface` & `IfOperStatusUp`),
                // ignoring interfaces that appeared/disappeared or reset counters between polls.
                let mut count = 0usize;
                for adapter in filtered.iter().copied().filter(|a| a.is_active_hardware()) {
                    if let Some(&(d_in, d_out)) = per_adapter_deltas.get(&adapter.luid) {
                        delta_down_bytes = delta_down_bytes.saturating_add(d_in);
                        delta_up_bytes = delta_up_bytes.saturating_add(d_out);
                        count += 1;
                    }
                }
                if count > 0 {
                    active_adapter_name = Some(format!("All ({count})"));
                }
            }
            AdapterSelectionMode::Single(target_name) => {
                let matched = filtered
                    .iter()
                    .copied()
                    .find(|a| a.matches_name(target_name))
                    .or_else(|| {
                        raw_adapters
                            .iter()
                            .filter(|a| {
                                show_all_interface || !is_hidden_adapter(a, hidden_connections)
                            })
                            .find(|a| a.matches_name(target_name))
                    });
                if let Some(adapter) = matched {
                    let switch_happened = self.selected_luid != Some(adapter.luid);
                    self.selected_luid = Some(adapter.luid);
                    active_adapter_name = Some(display_adapter_name(adapter));
                    if !switch_happened
                        && let Some(&(d_in, d_out)) = per_adapter_deltas.get(&adapter.luid)
                    {
                        delta_down_bytes = d_in;
                        delta_up_bytes = d_out;
                    }
                } else {
                    self.selected_luid = None;
                }
            }
            AdapterSelectionMode::AutoSelect => {
                let selected = self.selected_luid.and_then(|luid| {
                    filtered
                        .iter()
                        .copied()
                        .find(|a| a.luid == luid && a.is_up)
                });

                let (current, just_selected) = match selected {
                    Some(curr) if curr.is_active_hardware() => (Some(curr), false),
                    _ => {
                        let picked = pick_auto_adapter(&filtered, &per_adapter_deltas, None);
                        self.selected_luid = picked.map(|a| a.luid);
                        self.zero_traffic_ms = 0;
                        (picked, true)
                    }
                };

                if let Some(curr) = current {
                    let &(d_in, d_out) = per_adapter_deltas.get(&curr.luid).unwrap_or(&(0, 0));
                    delta_down_bytes = d_in;
                    delta_up_bytes = d_out;
                    active_adapter_name = Some(display_adapter_name(curr));

                    if !just_selected && d_in == 0 && d_out == 0 {
                        self.zero_traffic_ms = self.zero_traffic_ms.saturating_add(elapsed_ms);
                        if self.zero_traffic_ms >= AUTO_SELECT_FAILOVER_MS {
                            self.zero_traffic_ms = 0;
                            if let Some(better) =
                                pick_auto_adapter(&filtered, &per_adapter_deltas, Some(curr.luid))
                                && better.luid != curr.luid
                            {
                                self.selected_luid = Some(better.luid);
                                active_adapter_name = Some(display_adapter_name(better));
                                let &(b_in, b_out) =
                                    per_adapter_deltas.get(&better.luid).unwrap_or(&(0, 0));
                                delta_down_bytes = b_in;
                                delta_up_bytes = b_out;
                            }
                        }
                    } else if d_in > 0 || d_out > 0 {
                        self.zero_traffic_ms = 0;
                    }
                }
            }
        }

        let down_speed_bps = delta_down_bytes
            .saturating_mul(1000)
            .checked_div(elapsed_ms_safe)
            .unwrap_or(0);
        let up_speed_bps = delta_up_bytes
            .saturating_mul(1000)
            .checked_div(elapsed_ms_safe)
            .unwrap_or(0);

        let mut adapters_out = Vec::with_capacity(filtered.len());
        let mut details_out = Vec::with_capacity(filtered.len());
        for adapter in filtered {
            let info = adapter.to_adapter_info();
            let &(d_in, d_out) = per_adapter_deltas.get(&adapter.luid).unwrap_or(&(0, 0));
            let state = self.prev_by_luid.get(&adapter.luid);
            details_out.push(AdapterConnectionDetail {
                info: info.clone(),
                luid: adapter.luid,
                interface_type: adapter.interface_type,
                gateways: adapter.gateways.clone(),
                up_speed_bps: d_out.saturating_mul(1000) / elapsed_ms_safe,
                down_speed_bps: d_in.saturating_mul(1000) / elapsed_ms_safe,
                bytes_sent_session: state.map(|s| s.session_sent).unwrap_or(0),
                bytes_recv_session: state.map(|s| s.session_recv).unwrap_or(0),
                uptime_secs: state.map(|s| s.uptime_ms / 1000).unwrap_or(0),
            });
            adapters_out.push(info);
        }

        NetworkSample {
            up_speed_bps,
            down_speed_bps,
            delta_up_bytes,
            delta_down_bytes,
            active_adapter_name,
            adapters: adapters_out,
            connection_details: details_out,
        }
    }
}

impl Default for NetworkTracker {
    fn default() -> Self {
        Self::new()
    }
}

fn is_hidden_adapter(adapter: &RawAdapterSnapshot, hidden_connections: &[String]) -> bool {
    hidden_connections.iter().any(|hidden| {
        !hidden.is_empty()
            && (adapter.name.eq_ignore_ascii_case(hidden)
                || adapter.description.eq_ignore_ascii_case(hidden))
    })
}

pub fn filter_visible_adapters<'a>(
    raw_adapters: &'a [RawAdapterSnapshot],
    show_all_interface: bool,
    hidden_connections: &[String],
) -> Vec<&'a RawAdapterSnapshot> {
    raw_adapters
        .iter()
        .filter(|a| a.matches_filter(show_all_interface))
        .filter(|a| show_all_interface || !is_hidden_adapter(a, hidden_connections))
        .collect()
}

fn display_adapter_name(adapter: &RawAdapterSnapshot) -> String {
    if !adapter.description.is_empty() {
        adapter.description.clone()
    } else if !adapter.friendly_name.is_empty() {
        adapter.friendly_name.clone()
    } else {
        adapter.name.clone()
    }
}

fn pick_auto_adapter<'a>(
    candidates: &[&'a RawAdapterSnapshot],
    deltas: &HashMap<u64, (u64, u64)>,
    exclude_luid_when_idle: Option<u64>,
) -> Option<&'a RawAdapterSnapshot> {
    let hw_up: Vec<&RawAdapterSnapshot> = candidates
        .iter()
        .copied()
        .filter(|a| a.is_active_hardware())
        .collect();

    // 1. Prefer an active hardware interface with live traffic delta in this interval.
    if let Some(best_delta) = hw_up
        .iter()
        .copied()
        .filter(|a| Some(a.luid) != exclude_luid_when_idle)
        .filter_map(|a| {
            let &(d_in, d_out) = deltas.get(&a.luid)?;
            let sum = d_in.saturating_add(d_out);
            (sum > 0).then_some((sum, a))
        })
        .max_by_key(|(sum, _)| *sum)
        .map(|(_, a)| a)
    {
        return Some(best_delta);
    }

    // 2. Otherwise pick the active hardware interface with highest cumulative octets (TrafficMonitorDlg::AutoSelect).
    if let Some(best_total) = hw_up
        .iter()
        .copied()
        .filter(|a| Some(a.luid) != exclude_luid_when_idle)
        .max_by_key(|a| a.bytes_recv_total.saturating_add(a.bytes_sent_total))
        .filter(|a| a.bytes_recv_total.saturating_add(a.bytes_sent_total) > 0)
    {
        return Some(best_total);
    }

    // 3. Fallback to first active hardware interface, or any up interface.
    hw_up
        .into_iter()
        .next()
        .or_else(|| candidates.iter().copied().find(|a| a.is_up && !a.is_loopback))
        .or_else(|| candidates.first().copied())
}

#[derive(Default)]
struct AddressEnrichment {
    adapter_name: String,
    friendly_name: String,
    description: String,
    ipv4_addresses: Vec<String>,
    ipv6_addresses: Vec<String>,
    gateways: Vec<String>,
}

/// Queries live Windows network adapters using `GetIfTable2` + `GetAdaptersAddresses`.
pub fn discover_adapters() -> Vec<RawAdapterSnapshot> {
    let enrichment_by_luid = query_adapters_addresses();

    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let err = unsafe { GetIfTable2(&mut table_ptr) };
    if err != NO_ERROR || table_ptr.is_null() {
        return Vec::new();
    }

    let mut out = Vec::new();
    unsafe {
        let table = &*table_ptr;
        let rows: &[MIB_IF_ROW2] =
            std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
        out.reserve(rows.len());

        for row in rows {
            let luid = row.InterfaceLuid.Value;
            let alias = wide_buf_to_string(&row.Alias);
            let row_desc = wide_buf_to_string(&row.Description);
            let mac_len = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
            let mac_address = format_mac(&row.PhysicalAddress[..mac_len]);

            let rx_speed = if row.ReceiveLinkSpeed == u64::MAX {
                0
            } else {
                row.ReceiveLinkSpeed
            };
            let tx_speed = if row.TransmitLinkSpeed == u64::MAX {
                0
            } else {
                row.TransmitLinkSpeed
            };
            let link_speed_bps = tx_speed.max(rx_speed);

            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hardware = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            let is_up = row.OperStatus == IfOperStatusUp;
            let is_loopback = row.Type == IF_TYPE_SOFTWARE_LOOPBACK;

            let enriched = enrichment_by_luid.get(&luid);
            let name = enriched
                .map(|e| e.adapter_name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if !alias.is_empty() {
                        alias.clone()
                    } else {
                        row_desc.clone()
                    }
                });
            let friendly_name = enriched
                .map(|e| e.friendly_name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| alias.clone());
            let description = enriched
                .map(|e| e.description.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or(row_desc);

            out.push(RawAdapterSnapshot {
                luid,
                index: row.InterfaceIndex,
                name,
                description,
                friendly_name,
                ipv4_addresses: enriched
                    .map(|e| e.ipv4_addresses.clone())
                    .unwrap_or_default(),
                ipv6_addresses: enriched
                    .map(|e| e.ipv6_addresses.clone())
                    .unwrap_or_default(),
                gateways: enriched.map(|e| e.gateways.clone()).unwrap_or_default(),
                mac_address,
                link_speed_bps,
                interface_type: row.Type,
                is_up,
                is_hardware,
                is_loopback,
                is_filter,
                bytes_recv_total: row.InOctets,
                bytes_sent_total: row.OutOctets,
            });
        }

        FreeMibTable(table_ptr as *const core::ffi::c_void);
    }

    out
}

fn query_adapters_addresses() -> HashMap<u64, AddressEnrichment> {
    let mut size = 16 * 1024u32;
    let mut buffer: Vec<u8> = vec![0u8; size as usize];

    for _ in 0..4 {
        let ptr = buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let ret = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_GATEWAYS,
                None,
                Some(ptr),
                &mut size,
            )
        };
        if ret == NO_ERROR.0 {
            let mut map = HashMap::new();
            let mut curr = ptr;
            unsafe {
                while !curr.is_null() {
                    let adapter = &*curr;
                    let luid = adapter.Luid.Value;
                    let adapter_name = if !adapter.AdapterName.0.is_null() {
                        std::ffi::CStr::from_ptr(adapter.AdapterName.0 as *const i8)
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        String::new()
                    };
                    let description = crate::pdh::pwstr_to_string(adapter.Description.0);
                    let friendly_name = crate::pdh::pwstr_to_string(adapter.FriendlyName.0);

                    let mut ipv4_addresses = Vec::new();
                    let mut ipv6_addresses = Vec::new();
                    let mut uni = adapter.FirstUnicastAddress;
                    while !uni.is_null() {
                        let u = &*uni;
                        if let Some((ip, is_v6)) = sockaddr_to_ip(u.Address.lpSockaddr) {
                            if is_v6 {
                                ipv6_addresses.push(ip);
                            } else {
                                ipv4_addresses.push(ip);
                            }
                        }
                        uni = u.Next;
                    }

                    let mut gateways = Vec::new();
                    let mut gw = adapter.FirstGatewayAddress;
                    while !gw.is_null() {
                        let g = &*gw;
                        if let Some((ip, _)) = sockaddr_to_ip(g.Address.lpSockaddr) {
                            gateways.push(ip);
                        }
                        gw = g.Next;
                    }

                    map.insert(
                        luid,
                        AddressEnrichment {
                            adapter_name,
                            friendly_name,
                            description,
                            ipv4_addresses,
                            ipv6_addresses,
                            gateways,
                        },
                    );
                    curr = adapter.Next;
                }
            }
            return map;
        }
        if ret != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
        buffer.resize(size as usize, 0);
    }

    HashMap::new()
}

unsafe fn sockaddr_to_ip(
    sockaddr: *const windows::Win32::Networking::WinSock::SOCKADDR,
) -> Option<(String, bool)> {
    if sockaddr.is_null() {
        return None;
    }
    let family = unsafe { (*sockaddr).sa_family };
    if family == AF_INET {
        let sin = unsafe { &*(sockaddr as *const SOCKADDR_IN) };
        let octets = unsafe { sin.sin_addr.S_un.S_addr }.to_ne_bytes();
        return Some((Ipv4Addr::from(octets).to_string(), false));
    }
    if family == AF_INET6 {
        let sin6 = unsafe { &*(sockaddr as *const SOCKADDR_IN6) };
        let bytes = unsafe { sin6.sin6_addr.u.Byte };
        return Some((Ipv6Addr::from(bytes).to_string(), true));
    }
    None
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn format_mac(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_adapter(
        luid: u64,
        name: &str,
        is_hw: bool,
        is_up: bool,
        is_loopback: bool,
        rx: u64,
        tx: u64,
    ) -> RawAdapterSnapshot {
        RawAdapterSnapshot {
            luid,
            index: luid as u32,
            name: name.to_string(),
            description: name.to_string(),
            friendly_name: name.to_string(),
            ipv4_addresses: if is_hw {
                vec!["192.168.1.10".to_string()]
            } else {
                vec![]
            },
            ipv6_addresses: vec![],
            gateways: vec![],
            mac_address: "AA:BB:CC:DD:EE:FF".to_string(),
            link_speed_bps: 1_000_000_000,
            interface_type: if is_loopback {
                IF_TYPE_SOFTWARE_LOOPBACK
            } else {
                6
            },
            is_up,
            is_hardware: is_hw,
            is_loopback,
            is_filter: false,
            bytes_recv_total: rx,
            bytes_sent_total: tx,
        }
    }

    #[test]
    fn select_all_prevents_spikes_on_appear_disappear_and_reset() {
        let mut tracker = NetworkTracker::new();
        let mode = AdapterSelectionMode::SelectAll;

        // Tick 1: initial baseline for adapter 1
        let s1 = tracker.update(
            &[
                mk_adapter(1, "Eth0", true, true, false, 1_000_000, 500_000),
                mk_adapter(2, "Loopback", false, true, true, 9_999_999, 9_999_999),
            ],
            &mode,
            false,
            1000,
        );
        assert_eq!(s1.down_speed_bps, 0);
        assert_eq!(s1.up_speed_bps, 0);
        assert_eq!(s1.adapters.len(), 1); // Loopback excluded

        // Tick 2: adapter 1 increases by +2000/+1000, AND adapter 3 newly appears with 500MB cumulative!
        // Must NOT spike from adapter 3's baseline!
        let s2 = tracker.update(
            &[
                mk_adapter(1, "Eth0", true, true, false, 1_002_000, 501_000),
                mk_adapter(3, "WiFi", true, true, false, 500_000_000, 100_000_000),
            ],
            &mode,
            false,
            1000,
        );
        assert_eq!(s2.delta_down_bytes, 2000);
        assert_eq!(s2.delta_up_bytes, 1000);
        assert_eq!(s2.down_speed_bps, 2000);
        assert_eq!(s2.up_speed_bps, 1000);

        // Tick 3: adapter 3 counter resets to 100 (curr < prev), adapter 1 +5000/+2500 -> no spike!
        let s3 = tracker.update(
            &[
                mk_adapter(1, "Eth0", true, true, false, 1_007_000, 503_500),
                mk_adapter(3, "WiFi", true, true, false, 100, 50),
            ],
            &mode,
            false,
            1000,
        );
        assert_eq!(s3.delta_down_bytes, 5000);
        assert_eq!(s3.delta_up_bytes, 2500);
    }

    #[test]
    fn auto_select_switches_after_30_seconds_of_zero_traffic() {
        let mut tracker = NetworkTracker::new();
        let mode = AdapterSelectionMode::AutoSelect;

        // Initial poll: adapter 1 has higher cumulative traffic so it's selected initially.
        let s0 = tracker.update(
            &[
                mk_adapter(1, "Eth0", true, true, false, 10_000, 10_000),
                mk_adapter(2, "WiFi", true, true, false, 1_000, 1_000),
            ],
            &mode,
            false,
            1000,
        );
        assert_eq!(s0.active_adapter_name.as_deref(), Some("Eth0"));

        // 29 seconds of zero traffic on Eth0 while WiFi has traffic: stay on Eth0 until 30s elapsed.
        for sec in 1..=29 {
            let s = tracker.update(
                &[
                    mk_adapter(1, "Eth0", true, true, false, 10_000, 10_000),
                    mk_adapter(2, "WiFi", true, true, false, 1_000 + sec * 500, 1_000 + sec * 100),
                ],
                &mode,
                false,
                1000,
            );
            assert_eq!(s.active_adapter_name.as_deref(), Some("Eth0"));
        }

        // 30th second with 0 bytes on Eth0 -> switches to WiFi!
        let s30 = tracker.update(
            &[
                mk_adapter(1, "Eth0", true, true, false, 10_000, 10_000),
                mk_adapter(2, "WiFi", true, true, false, 1_000 + 30 * 500, 1_000 + 30 * 100),
            ],
            &mode,
            false,
            1000,
        );
        assert_eq!(s30.active_adapter_name.as_deref(), Some("WiFi"));
        assert_eq!(s30.down_speed_bps, 500);
        assert_eq!(s30.up_speed_bps, 100);
    }

    #[test]
    fn single_mode_and_filter_and_session_stats() {
        let mut tracker = NetworkTracker::new();
        let mode = AdapterSelectionMode::Single("WiFi".to_string());
        let mut loopback = mk_adapter(2, "Loopback", false, true, true, 500, 500);
        loopback.ipv4_addresses = vec!["127.0.0.1".to_string()];
        let mut sw_dup = mk_adapter(3, "WFP Filter", false, true, false, 100, 100);
        sw_dup.is_filter = true;

        let wifi_1 = mk_adapter(1, "WiFi", true, true, false, 10_000, 5_000);
        let s1 = tracker.update(&[wifi_1, loopback.clone(), sw_dup.clone()], &mode, false, 500);
        assert_eq!(s1.active_adapter_name.as_deref(), Some("WiFi"));
        assert_eq!(s1.adapters.len(), 1);
        assert_eq!(s1.down_speed_bps, 0);

        let wifi_2 = mk_adapter(1, "WiFi", true, true, false, 12_500, 6_000);
        let s2 = tracker.update(&[wifi_2, loopback.clone(), sw_dup.clone()], &mode, false, 500);
        // 2500 bytes in 500ms = 5000 B/s
        assert_eq!(s2.delta_down_bytes, 2500);
        assert_eq!(s2.delta_up_bytes, 1000);
        assert_eq!(s2.down_speed_bps, 5000);
        assert_eq!(s2.up_speed_bps, 2000);
        assert_eq!(s2.connection_details[0].bytes_recv_session, 2500);
        assert_eq!(s2.connection_details[0].bytes_sent_session, 1000);

        // show_all_interface = true includes loopback and filter
        let wifi_3 = mk_adapter(1, "WiFi", true, true, false, 12_500, 6_000);
        let s3 = tracker.update(&[wifi_3, loopback, sw_dup], &mode, true, 500);
        assert_eq!(s3.adapters.len(), 3);
    }

    #[test]
    fn live_adapter_discovery_succeeds() {
        let raw = discover_adapters();
        assert!(!raw.is_empty(), "GetIfTable2 should find at least loopback/adapters");
        let mut tracker = NetworkTracker::new();
        let sample = tracker.update(&raw, &AdapterSelectionMode::AutoSelect, false, 1000);
        assert_eq!(sample.up_speed_bps, 0);
        assert_eq!(sample.down_speed_bps, 0);
        assert!(!sample.adapters.is_empty(), "should discover non-loopback adapters on host");
    }

    #[test]
    fn hidden_connections_excludes_in_auto_and_select_all_unless_show_all_interface() {
        let mut hidden_by_name = mk_adapter(1, "{HIDDEN-GUID}", true, true, false, 100_000, 50_000);
        hidden_by_name.description = "Virtual Hidden NIC".to_string();

        let mut hidden_by_desc = mk_adapter(2, "{OTHER-GUID}", true, true, false, 80_000, 40_000);
        hidden_by_desc.description = "Corporate VPN Adapter".to_string();

        let visible = mk_adapter(3, "{VISIBLE-GUID}", true, true, false, 10_000, 5_000);

        let hidden = vec![
            "{HIDDEN-GUID}".to_string(),
            "Corporate VPN Adapter".to_string(),
        ];

        // 1. AutoSelect with show_all_interface = false excludes hidden adapters even with higher totals/deltas.
        let mut auto_tracker = NetworkTracker::new();
        let a1 = auto_tracker.update_with_hidden(
            &[hidden_by_name.clone(), hidden_by_desc.clone(), visible.clone()],
            &AdapterSelectionMode::AutoSelect,
            false,
            &hidden,
            1000,
        );
        assert_eq!(a1.adapters.len(), 1);
        assert_eq!(a1.adapters[0].name, "{VISIBLE-GUID}");
        assert_eq!(a1.active_adapter_name.as_deref(), Some("{VISIBLE-GUID}"));

        let mut hidden_by_name_t2 = hidden_by_name.clone();
        hidden_by_name_t2.bytes_recv_total += 9_000;
        let mut hidden_by_desc_t2 = hidden_by_desc.clone();
        hidden_by_desc_t2.bytes_recv_total += 7_000;
        let mut visible_t2 = visible.clone();
        visible_t2.bytes_recv_total += 1_200;
        visible_t2.bytes_sent_total += 300;

        let a2 = auto_tracker.update_with_hidden(
            &[hidden_by_name_t2.clone(), hidden_by_desc_t2.clone(), visible_t2.clone()],
            &AdapterSelectionMode::AutoSelect,
            false,
            &hidden,
            1000,
        );
        assert_eq!(a2.active_adapter_name.as_deref(), Some("{VISIBLE-GUID}"));
        assert_eq!(a2.delta_down_bytes, 1_200);
        assert_eq!(a2.delta_up_bytes, 300);

        // With show_all_interface = true, hidden adapters are included again and highest-total/delta is eligible.
        let mut auto_show_all = NetworkTracker::new();
        let sa1 = auto_show_all.update_with_hidden(
            &[hidden_by_name.clone(), hidden_by_desc.clone(), visible.clone()],
            &AdapterSelectionMode::AutoSelect,
            true,
            &hidden,
            1000,
        );
        assert_eq!(sa1.adapters.len(), 3);
        assert_eq!(sa1.active_adapter_name.as_deref(), Some("Virtual Hidden NIC"));

        // 2. SelectAll with show_all_interface = false excludes hidden adapters from count, list, and summed deltas.
        let mut select_all_tracker = NetworkTracker::new();
        let s1 = select_all_tracker.update_with_hidden(
            &[hidden_by_name, hidden_by_desc, visible],
            &AdapterSelectionMode::SelectAll,
            false,
            &hidden,
            1000,
        );
        assert_eq!(s1.adapters.len(), 1);
        assert_eq!(s1.active_adapter_name.as_deref(), Some("All (1)"));

        let s2 = select_all_tracker.update_with_hidden(
            &[hidden_by_name_t2.clone(), hidden_by_desc_t2.clone(), visible_t2.clone()],
            &AdapterSelectionMode::SelectAll,
            false,
            &hidden,
            1000,
        );
        assert_eq!(s2.adapters.len(), 1);
        assert_eq!(s2.active_adapter_name.as_deref(), Some("All (1)"));
        assert_eq!(s2.delta_down_bytes, 1_200);
        assert_eq!(s2.delta_up_bytes, 300);

        // With show_all_interface = true, SelectAll includes all 3 adapters and sums all deltas.
        let mut hidden_by_name_t3 = hidden_by_name_t2;
        hidden_by_name_t3.bytes_recv_total += 2_000;
        let mut hidden_by_desc_t3 = hidden_by_desc_t2;
        hidden_by_desc_t3.bytes_recv_total += 3_000;
        let mut visible_t3 = visible_t2;
        visible_t3.bytes_recv_total += 500;
        visible_t3.bytes_sent_total += 100;

        let s3 = select_all_tracker.update_with_hidden(
            &[hidden_by_name_t3, hidden_by_desc_t3, visible_t3],
            &AdapterSelectionMode::SelectAll,
            true,
            &hidden,
            1000,
        );
        assert_eq!(s3.adapters.len(), 3);
        assert_eq!(s3.active_adapter_name.as_deref(), Some("All (3)"));
        assert_eq!(s3.delta_down_bytes, 5_500);
        assert_eq!(s3.delta_up_bytes, 100);
    }
}
