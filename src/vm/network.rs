//! The guest's IPv4 network, as it tells the Mac (`__vm-network`): the Mac compares it
//! with its own networks, because a VM on a network the Mac also has cannot reach the
//! internet (the Mac sends the answers out of its own interface).

use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

/// eth0's address and the router the Mac's DHCP server named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestNetwork {
    pub address: Ipv4Addr,
    pub prefix: u8,
    pub gateway: Ipv4Addr,
}

impl GuestNetwork {
    /// The network's first address and prefix, like `192.168.64.0/24`.
    pub fn cidr(&self) -> String {
        let bits = u32::from(self.address) & mask(self.prefix);
        format!("{}/{}", Ipv4Addr::from(bits), self.prefix)
    }
}

/// The netmask of a prefix length, as a number.
pub fn mask(prefix: u8) -> u32 {
    match prefix {
        0 => 0,
        p => u32::MAX << (32 - u32::from(p.min(32))),
    }
}

/// The default route's gateway on `device`, from `/proc/net/route`.
pub fn gateway_from_routes(text: &str, device: &str) -> Option<Ipv4Addr> {
    text.lines().skip(1).find_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        if *f.first()? != device {
            return None;
        }
        let number = |at: usize| u32::from_str_radix(f.get(at)?, 16).ok();
        let (dest, gateway, mask) = (number(1)?, number(2)?, number(7)?);
        // The address bytes in network order, printed as the CPU's own number.
        (dest == 0 && mask == 0 && gateway != 0).then(|| Ipv4Addr::from(gateway.to_ne_bytes()))
    })
}

/// What the kernel's DHCP client set up on eth0.
#[cfg(target_os = "linux")]
pub fn read() -> std::io::Result<GuestNetwork> {
    let routes = std::fs::read_to_string("/proc/net/route")?;
    Ok(GuestNetwork {
        address: super::dhcp::eth0_address()?.into(),
        prefix: u32::from_be_bytes(super::dhcp::eth0_netmask()?).count_ones() as u8,
        gateway: gateway_from_routes(&routes, "eth0")
            .ok_or_else(|| std::io::Error::other("eth0 has no default route"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTES: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
        eth0\t0040A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n\
        podbag0\t00004D0A\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n\
        eth0\t00000000\t0140A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n";

    #[test]
    #[cfg(target_endian = "little")]
    fn the_gateway_is_the_default_route_of_the_device() {
        assert_eq!(
            gateway_from_routes(ROUTES, "eth0"),
            Some(Ipv4Addr::new(192, 168, 64, 1))
        );
        assert_eq!(gateway_from_routes(ROUTES, "podbag0"), None);
        assert_eq!(gateway_from_routes("", "eth0"), None);
    }

    #[test]
    fn the_network_is_named_by_its_first_address() {
        let guest = GuestNetwork {
            address: Ipv4Addr::new(192, 168, 64, 2),
            prefix: 24,
            gateway: Ipv4Addr::new(192, 168, 64, 1),
        };
        assert_eq!(guest.cidr(), "192.168.64.0/24");
        let text = serde_json::to_string(&guest).unwrap();
        assert_eq!(
            text,
            r#"{"address":"192.168.64.2","prefix":24,"gateway":"192.168.64.1"}"#
        );
        assert_eq!(serde_json::from_str::<GuestNetwork>(&text).unwrap(), guest);
    }
}
