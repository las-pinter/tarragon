//! What a link download may reach and what it may deliver: public hosts only,
//! and bytes that start as a supported image.

use std::fmt;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// The bytes read before the image check. The longest magic number checked
/// (WebP) needs twelve.
const HEAD_BYTES: usize = 12;

/// A link host that resolves only to addresses outside the public internet.
#[derive(Debug)]
pub(super) struct PrivateHost;

impl fmt::Display for PrivateHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the link points to a private network address")
    }
}

impl std::error::Error for PrivateHost {}

/// A resolver that keeps only public addresses. ureq calls it for the link
/// and for every redirect, so a public link cannot redirect into the local
/// network. The proxy host from the configuration resolves unchanged; behind
/// a proxy that resolves names itself, the link host is not checked here.
#[derive(Debug, Default)]
pub(super) struct PublicResolver<R = DefaultResolver> {
    inner: R,
}

impl<R: Resolver> Resolver for PublicResolver<R> {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let resolved = self.inner.resolve(uri, config, timeout)?;
        let is_proxy = config
            .proxy()
            .is_some_and(|proxy| Some(proxy.host()) == uri.host());
        if is_proxy {
            return Ok(resolved);
        }
        let mut public = self.empty();
        for address in resolved.iter().filter(|address| is_public(address.ip())) {
            public.push(*address);
        }
        if public.is_empty() {
            return Err(ureq::Error::Other(Box::new(PrivateHost)));
        }
        Ok(public)
    }
}

/// Whether `ip` is an address on the public internet.
///
/// The test is a deny-list of the special-use ranges. It is not exhaustive,
/// but it covers loopback, private, link-local (the cloud metadata address),
/// and the forms that tunnel to them. An IPv6 form that carries an IPv4
/// address (mapped, compatible, NAT64, or 6to4) is judged by the IPv4 address
/// it carries, since a translator delivers to that one.
pub(super) fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => match embedded_v4(ip) {
            Some(embedded) => is_public_v4(embedded),
            None => is_public_v6(ip),
        },
    }
}

/// The IPv4 address an IPv6 address carries: `::ffff:a.b.c.d` (mapped),
/// `::a.b.c.d` (compatible), `64:ff9b::a.b.c.d` (NAT64), and
/// `2002:aabb:ccdd::` (6to4).
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let segments = ip.segments();
    let octets = ip.octets();
    let tail = Ipv4Addr::new(octets[12], octets[13], octets[14], octets[15]);
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return Some(mapped);
    }
    if segments[..6] == [0; 6] || segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return Some(tail);
    }
    if segments[0] == 0x2002 {
        return Some(Ipv4Addr::new(octets[2], octets[3], octets[4], octets[5]));
    }
    None
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [first, second, third, _] = ip.octets();
    let shared = first == 100 && (64..128).contains(&second);
    let protocol_assignments = first == 192 && second == 0 && third == 0;
    let benchmarking = first == 198 && (second == 18 || second == 19);
    let reserved = first >= 240;
    let this_network = first == 0;
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || shared
        || protocol_assignments
        || benchmarking
        || reserved
        || this_network)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let unique_local = segments[0] & 0xfe00 == 0xfc00;
    let link_local = segments[0] & 0xffc0 == 0xfe80;
    let documentation = segments[0] == 0x2001 && segments[1] == 0x0db8;
    let local_nat64 = segments[0] == 0x64 && segments[1] == 0xff9b && segments[2] == 1;
    let discard = segments[..4] == [0x0100, 0, 0, 0];
    let protocol_assignments = segments[0] == 0x2001 && segments[1] < 0x0200;
    !(ip.is_multicast()
        || unique_local
        || link_local
        || documentation
        || local_nat64
        || discard
        || protocol_assignments)
}

/// Whether a response of this content type may be an image. A missing type
/// and the generic binary type pass to the byte check; a page does not.
pub(super) fn may_be_image(content_type: Option<&str>) -> bool {
    let Some(content_type) = content_type else {
        return true;
    };
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    essence.is_empty() || essence.starts_with("image/") || essence == "application/octet-stream"
}

/// Read a body whose first bytes `sniff` accepts. The rest is read only after
/// the check, so a page or other file stops after a few bytes. A read error
/// goes through `read_error` for its user-facing text.
pub(super) fn read_image(
    mut body: impl Read,
    sniff: impl Fn(&[u8]) -> bool,
    read_error: impl Fn(std::io::Error) -> String,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(HEAD_BYTES);
    (&mut body)
        .take(HEAD_BYTES as u64)
        .read_to_end(&mut bytes)
        .map_err(&read_error)?;
    if !sniff(&bytes) {
        return Err("the link is not a supported image".to_owned());
    }
    body.read_to_end(&mut bytes).map_err(&read_error)?;
    Ok(bytes)
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
