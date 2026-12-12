use std::net::{IpAddr, Ipv4Addr, SocketAddr};

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [first, second, third, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || first == 0
                || first >= 240
                || (first == 100 && (64..128).contains(&second))
                || (first == 198 && (18..20).contains(&second))
                || (first == 192 && second == 0 && third == 0))
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            let joined =
                |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
            let embedded = match segments {
                [0x64, 0xff9b, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..] => {
                    Some(joined(high, low))
                }
                _ => v6.to_ipv4(),
            };
            match embedded {
                Some(v4) => public_address(IpAddr::V4(v4)),
                None => {
                    !(v6.is_loopback()
                        || v6.is_unspecified()
                        || v6.is_multicast()
                        || v6.is_unique_local()
                        || v6.is_unicast_link_local()
                        || segments[..2] == [0x64, 0xff9b]
                        || segments[..2] == [0x2001, 0]
                        || segments[0] & 0xffc0 == 0xfec0)
                }
            }
        }
    }
}

fn public_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.contains('.')
        && ![".local", ".localhost", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|local| name.ends_with(local))
}

pub(crate) fn public_host(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => public_name(name),
        Some(url::Host::Ipv4(address)) => public_address(IpAddr::V4(address)),
        Some(url::Host::Ipv6(address)) => public_address(IpAddr::V6(address)),
        None => false,
    }
}

pub(crate) async fn public_addresses(host: &str) -> std::io::Result<Vec<SocketAddr>> {
    let addresses: Vec<_> = tokio::net::lookup_host((host, 0)).await?.collect();
    if addresses.is_empty() || !addresses.iter().all(|address| public_address(address.ip())) {
        return Err(std::io::Error::other("Only public addresses are allowed"));
    }
    Ok(addresses)
}

pub(crate) struct PublicResolver;

impl reqwest_mcp::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest_mcp::dns::Name) -> reqwest_mcp::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = public_addresses(&host).await?;
            let addresses: reqwest_mcp::dns::Addrs = Box::new(addresses.into_iter());
            Ok(addresses)
        })
    }
}
