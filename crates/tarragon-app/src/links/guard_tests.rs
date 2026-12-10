//! Tests for the link download guard: public hosts and image bodies only.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, TcpListener};

use ureq::Proxy;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

use super::{PrivateHost, PublicResolver, is_public, may_be_image, read_image};
use crate::links::fetch::fetch_https;

fn ip(text: &str) -> IpAddr {
    text.parse().expect("an address")
}

#[test]
fn local_and_reserved_addresses_are_not_public() {
    for address in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "255.255.255.255",
        "224.0.0.1",
        "240.0.0.1",
        "192.0.2.1",
        "::1",
        "::",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "ff02::1",
        "2001:db8::1",
        "::ffff:127.0.0.1",
        "::ffff:192.168.0.1",
        "192.0.0.8",
        "198.18.0.1",
        "198.19.255.255",
        "::10.0.0.1",
        "::127.0.0.1",
        "64:ff9b::127.0.0.1",
        "64:ff9b::192.168.1.1",
        "64:ff9b:1::1",
        "2002:7f00:1::",
        "2002:c0a8:101::1",
        "100::1",
        "2001::1",
        "2001:1ff::1",
    ] {
        assert!(!is_public(ip(address)), "{address} must not be public");
    }
}

#[test]
fn internet_addresses_are_public() {
    for address in [
        "1.1.1.1",
        "93.184.215.14",
        "172.32.0.1",
        "100.128.0.1",
        "2606:4700::1111",
        "::ffff:8.8.8.8",
        "198.20.0.1",
        "64:ff9b::8.8.8.8",
        "2002:808:808::1",
    ] {
        assert!(is_public(ip(address)), "{address} must be public");
    }
}

#[test]
fn a_page_type_is_not_an_image_and_a_missing_type_may_be() {
    assert!(may_be_image(None));
    assert!(may_be_image(Some("")));
    assert!(may_be_image(Some("image/png")));
    assert!(may_be_image(Some("Image/JPEG; charset=binary")));
    assert!(may_be_image(Some("application/octet-stream")));
    assert!(!may_be_image(Some("text/html; charset=utf-8")));
    assert!(!may_be_image(Some("application/json")));
}

/// A body that panics when read past `allowed` bytes.
struct Guarded {
    bytes: Vec<u8>,
    position: usize,
    allowed: usize,
}

impl Read for Guarded {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let end = (self.position + buffer.len()).min(self.bytes.len());
        assert!(end <= self.allowed, "read past byte {}", self.allowed);
        let count = end - self.position;
        buffer[..count].copy_from_slice(&self.bytes[self.position..end]);
        self.position = end;
        Ok(count)
    }
}

#[test]
fn a_body_that_is_not_an_image_stops_after_its_first_bytes() {
    let page = Guarded {
        bytes: b"<!doctype html><html>a long page</html>".to_vec(),
        position: 0,
        allowed: 12,
    };
    let error = read_image(
        page,
        |head| head.starts_with(b"\x89PNG"),
        |error| error.to_string(),
    )
    .expect_err("a page is refused");
    assert_eq!(error, "the link is not a supported image");
}

#[test]
fn an_image_body_is_read_whole() {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(std::iter::repeat_n(7_u8, 100));
    let body = Guarded {
        bytes: png.clone(),
        position: 0,
        allowed: usize::MAX,
    };
    let bytes = read_image(
        body,
        |head| head.starts_with(b"\x89PNG"),
        |error| error.to_string(),
    )
    .expect("a PNG is read");
    assert_eq!(bytes, png);
}

#[test]
fn a_link_to_this_machine_is_refused_before_it_connects() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    listener.set_nonblocking(true).expect("non-blocking");
    let port = listener.local_addr().expect("the port").port();
    for host in ["127.0.0.1", "localhost"] {
        let error = fetch_https(&format!("https://{host}:{port}/a.png?token=abc"))
            .expect_err("a local host is refused");
        assert_eq!(
            error, "the link points to a private network address",
            "{host}"
        );
    }
    assert!(listener.accept().is_err(), "nothing connected to the port");
}

#[test]
fn a_plain_http_link_is_refused() {
    let error = fetch_https("http://example.com/a.png").expect_err("http is refused");
    assert_eq!(error, "the link does not use HTTPS");
}

/// A resolver that answers every host with the same fixed addresses.
#[derive(Debug)]
struct Fixed(Vec<SocketAddr>);

impl Resolver for Fixed {
    fn resolve(
        &self,
        _uri: &Uri,
        _config: &Config,
        _timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for address in &self.0 {
            out.push(*address);
        }
        Ok(out)
    }
}

fn addresses(texts: &[&str]) -> Vec<SocketAddr> {
    texts
        .iter()
        .map(|text| text.parse().expect("a socket address"))
        .collect()
}

fn resolve(answer: &[&str], uri: &str, config: &Config) -> Result<Vec<SocketAddr>, ureq::Error> {
    let resolver = PublicResolver {
        inner: Fixed(addresses(answer)),
    };
    let uri: Uri = uri.parse().expect("a URI");
    resolver
        .resolve(&uri, config, NextTimeout::default())
        .map(|resolved| resolved.to_vec())
}

#[test]
fn a_redirect_host_that_resolves_to_the_local_network_is_refused() {
    // ureq resolves every hop, so a redirect target takes this same path.
    let config = Config::builder().proxy(None).build();
    let error = resolve(
        &["169.254.169.254:443", "[fd00::1]:443"],
        "https://metadata.example/latest",
        &config,
    )
    .expect_err("only private addresses");
    let ureq::Error::Other(inner) = error else {
        panic!("a private host error, not {error}");
    };
    assert!(inner.is::<PrivateHost>());
}

#[test]
fn a_mixed_answer_keeps_only_its_public_addresses() {
    let config = Config::builder().proxy(None).build();
    let kept = resolve(
        &[
            "10.0.0.5:443",
            "93.184.215.14:443",
            "[::1]:443",
            "[2606:4700::1111]:443",
        ],
        "https://mixed.example/a.png",
        &config,
    )
    .expect("a public address remains");
    assert_eq!(
        kept,
        addresses(&["93.184.215.14:443", "[2606:4700::1111]:443"])
    );
}

#[test]
fn the_configured_proxy_host_resolves_unchanged_and_others_do_not() {
    let proxy = Proxy::new("http://proxy.internal:3128").expect("a proxy");
    let config = Config::builder().proxy(Some(proxy)).build();
    let answer = ["10.0.0.9:3128"];
    let kept = resolve(&answer, "http://proxy.internal:3128", &config).expect("the proxy resolves");
    assert_eq!(kept, addresses(&answer));
    assert!(resolve(&answer, "https://other.internal/a.png", &config).is_err());
}
