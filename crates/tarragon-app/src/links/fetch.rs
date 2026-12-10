//! The HTTPS transport: one request through the platform's verifier.

use std::time::Duration;

use ureq::Agent;
use ureq::http::header::CONTENT_TYPE;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::DefaultConnector;

use super::guard::{PrivateHost, PublicResolver, may_be_image, read_image};

/// How long one download may take, redirects and body included.
const TIMEOUT: Duration = Duration::from_secs(20);
/// The largest body a link may deliver.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// What a download does with a link: fetch its bytes, or say why not.
pub(crate) type Fetch = dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync;

/// Fetch a link over HTTPS through the platform's certificate verifier.
///
/// Every hop must use HTTPS and reach a public address. A response whose
/// type is not an image, or whose first bytes are not a supported image,
/// stops before the rest of the body is read.
pub(crate) fn fetch_https(url: &str) -> Result<Vec<u8>, String> {
    let config = Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .https_only(true)
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build();
    let agent = Agent::with_parts(
        config,
        DefaultConnector::new(),
        PublicResolver::<DefaultResolver>::default(),
    );
    let mut response = agent.get(url).call().map_err(fetch_error)?;
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    if !may_be_image(content_type) {
        return Err("the link is not an image".to_owned());
    }
    let body = response.body_mut().with_config().limit(MAX_BYTES).reader();
    read_image(body, |head| super::sniff(head).is_some(), read_error)
}

/// The user-facing reason for a failed body read. The body reader wraps
/// ureq's own error, such as the size limit, in an I/O error.
fn read_error(error: std::io::Error) -> String {
    let kind = error.kind();
    let Some(inner) = error.into_inner() else {
        return format!("the download failed: {kind}");
    };
    match inner.downcast::<ureq::Error>() {
        Ok(inner) => fetch_error(*inner),
        Err(inner) => inner.to_string(),
    }
}

/// The user-facing reason for a failed fetch, without the raw URL.
///
/// A malformed link can carry a query token, and ureq's own text for a bad
/// URI embeds the whole URI.
fn fetch_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("the server answered {code}"),
        ureq::Error::BadUri(_) => "the link is not a valid URL".to_owned(),
        ureq::Error::HostNotFound => "the host was not found".to_owned(),
        ureq::Error::Timeout(_) => "the download timed out".to_owned(),
        ureq::Error::RequireHttpsOnly(_) => "the link does not use HTTPS".to_owned(),
        ureq::Error::Other(other) if other.is::<PrivateHost>() => PrivateHost.to_string(),
        ureq::Error::BodyExceedsLimit(limit) => {
            format!("the image is larger than {limit} bytes")
        }
        other => other.to_string(),
    }
}
