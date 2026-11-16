//! Addresses the server may call when the URL comes from someone else: a
//! link a member wrote, an endpoint an admin typed. Everything a host
//! resolves to must be on the public internet, and the caller connects to
//! the addresses that were checked (`reqwest`'s `resolve_to_addrs`), so DNS
//! can't answer differently between the check and the connection.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::bail;

/// The addresses to connect to for `host` (a name or an address literal,
/// with or without brackets). Unless `allow_private`, all of them must be
/// public.
pub async fn addrs(host: &str, port: u16, allow_private: bool) -> anyhow::Result<Vec<SocketAddr>> {
    match resolve(host, port, allow_private).await {
        Ok(addrs) => Ok(addrs),
        Err(Refusal::Lookup) => bail!("no addresses"),
        Err(Refusal::NotPublic) => bail!("not a public address"),
    }
}

/// Why [`resolve`] gave no addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The name didn't resolve, now: worth asking again later.
    Lookup,
    /// It resolved to an address that isn't on the public internet.
    NotPublic,
}

/// [`addrs`], telling a failed lookup from a private answer.
pub async fn resolve(
    host: &str,
    port: u16,
    allow_private: bool,
) -> Result<Vec<SocketAddr>, Refusal> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
        .await
        .map_err(|_| Refusal::Lookup)?
        .collect();
    if addrs.is_empty() {
        return Err(Refusal::Lookup);
    }
    if !allow_private && !addrs.iter().all(|a| is_public(a.ip())) {
        return Err(Refusal::NotPublic);
    }
    Ok(addrs)
}

/// Whether an address is on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let s = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64
                || (s[0] == 0x2002) // 6to4 embeds any IPv4 address
                || v6 == Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0, 1))
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT
        || (a == 192 && b == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || a >= 240)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn names_for_this_machine_are_refused() {
        assert!(addrs("localhost", 80, false).await.is_err());
        assert!(addrs("[::1]", 80, false).await.is_err());
        assert!(addrs("127.0.0.1", 80, true).await.is_ok());
        assert_eq!(
            resolve("localhost", 80, false).await.err(),
            Some(Refusal::NotPublic)
        );
        assert_eq!(
            resolve("no-such-host.invalid", 80, false).await.err(),
            Some(Refusal::Lookup)
        );
    }
}
