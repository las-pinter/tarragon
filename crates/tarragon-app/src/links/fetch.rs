//! The HTTPS transport: one request through the platform's verifier.

use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig};

/// How long one download may take, redirects and body included.
const TIMEOUT: Duration = Duration::from_secs(20);
/// The largest body a link may deliver.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// What a download does with a link: fetch its bytes, or say why not.
pub(crate) type Fetch = dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync;

/// Fetch a link over HTTPS through the platform's certificate verifier.
pub(crate) fn fetch_https(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent();
    let mut response = agent.get(url).call().map_err(fetch_error)?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .map_err(fetch_error)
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
        ureq::Error::BodyExceedsLimit(limit) => {
            format!("the image is larger than {limit} bytes")
        }
        other => other.to_string(),
    }
}
