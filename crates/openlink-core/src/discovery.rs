//! LAN discovery (specification §10): the PC advertises `_openlink._tcp.local.` over mDNS on
//! suitable interfaces only. Discovery data is unauthenticated; the phone uses it only to find
//! addresses for a PC it already trusts and then verifies the PC by its pinned fingerprint.

use std::net::{IpAddr, Ipv4Addr};

use mdns_sd::{IfKind, IfPredicate, ServiceDaemon, ServiceInfo};

use crate::identity::Fingerprint;

/// DNS-SD service type.
pub const SERVICE_TYPE: &str = "_openlink._tcp.local.";
/// TTL of the PTR, SRV and TXT records, so a crashed PC disappears within two minutes.
pub const RECORD_TTL_SECS: u32 = 120;

/// Adapter names of virtual, tunnel and loopback adapters that are excluded by default. A phone
/// on the user's Wi-Fi cannot reach them, and advertising there leaks the PC's identifier into
/// virtual networks (spike S2).
const EXCLUDED_ADAPTERS: &[&str] = &[
    "loopback",
    "vethernet",
    "hyper-v",
    "vmware",
    "virtualbox",
    "wsl",
    "docker",
    "tailscale",
    "zerotier",
    "wireguard",
    "openvpn",
    "tap-",
    "bluetooth",
    "npcap",
    "vpn",
];

/// Whether an adapter name looks virtual.
pub fn is_virtual_adapter(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    EXCLUDED_ADAPTERS
        .iter()
        .any(|pattern| lower.contains(pattern))
}

/// Private IPv4 ranges a home or office LAN uses (RFC 1918). Link-local, loopback, CGNAT and
/// public addresses are excluded.
pub fn is_lan_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

fn suitable(interface: &if_addrs::Interface) -> bool {
    interface.is_oper_up()
        && !interface.is_loopback()
        && !is_virtual_adapter(&interface.name)
        && match interface.ip() {
            IpAddr::V4(ip) => is_lan_ipv4(ip),
            IpAddr::V6(_) => false,
        }
}

/// The LAN IPv4 addresses of suitable interfaces, in the order the OS lists them.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for interface in interfaces.iter().filter(|i| suitable(i)) {
        if let IpAddr::V4(ip) = interface.ip()
            && !out.contains(&ip)
        {
            out.push(ip);
        }
    }
    out
}

/// A running advertisement. Dropping it without [`Advertiser::stop`] still shuts the daemon
/// down; `stop` additionally sends goodbye packets and waits for them.
pub struct Advertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

/// mDNS could not be started.
#[derive(Debug, thiserror::Error)]
#[error("mDNS advertisement failed: {0}")]
pub struct DiscoveryError(String);

impl Advertiser {
    /// Advertises `port` for `fingerprint` on suitable interfaces. Instance and host names are
    /// `openlink-<first 8 characters of the device ID>`; TXT records are `v=1` and `id`.
    pub fn start(fingerprint: &Fingerprint, port: u16) -> Result<Self, DiscoveryError> {
        let error = |e: mdns_sd::Error| DiscoveryError(e.to_string());
        let daemon = ServiceDaemon::new().map_err(error)?;
        daemon.disable_interface(IfKind::All).map_err(error)?;
        daemon
            .enable_interface(IfKind::Predicate(IfPredicate::new(suitable)))
            .map_err(error)?;
        let short = fingerprint.short().to_ascii_lowercase().replace('_', "-");
        let instance = format!("openlink-{short}");
        let host = format!("{instance}.local.");
        let id = fingerprint.device_id();
        let mut info = ServiceInfo::new(
            SERVICE_TYPE,
            &instance,
            &host,
            (),
            port,
            &[("v", "1"), ("id", id.as_str())][..],
        )
        .map_err(error)?
        .enable_addr_auto();
        info.set_other_ttl(RECORD_TTL_SECS).map_err(error)?;
        info.set_host_ttl(RECORD_TTL_SECS).map_err(error)?;
        let fullname = info.get_fullname().to_owned();
        daemon.register(info).map_err(error)?;
        Ok(Self { daemon, fullname })
    }

    /// Withdraws the advertisement (goodbye packets) and stops the daemon.
    pub fn stop(self) {
        if let Ok(rx) = self.daemon.unregister(&self.fullname) {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
        if let Ok(rx) = self.daemon.shutdown() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_adapters_are_excluded() {
        assert!(is_virtual_adapter("vEthernet (WSL (Hyper-V firewall))"));
        assert!(is_virtual_adapter("VMware Network Adapter VMnet8"));
        assert!(is_virtual_adapter("Loopback Pseudo-Interface 1"));
        assert!(!is_virtual_adapter("Wi-Fi"));
        assert!(!is_virtual_adapter("Ethernet"));
    }

    #[test]
    fn only_private_ipv4_is_lan() {
        assert!(is_lan_ipv4(Ipv4Addr::new(192, 168, 1, 20)));
        assert!(is_lan_ipv4(Ipv4Addr::new(10, 0, 0, 2)));
        assert!(is_lan_ipv4(Ipv4Addr::new(172, 20, 1, 1)));
        assert!(!is_lan_ipv4(Ipv4Addr::new(169, 254, 1, 1)));
        assert!(!is_lan_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_lan_ipv4(Ipv4Addr::new(8, 8, 8, 8)));
    }
}
