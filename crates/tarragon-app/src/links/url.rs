//! What a log may say about a link.

/// The link text with its path, query, and user info removed, so a log line
/// cannot carry a token or a password.
#[must_use]
pub fn redacted(url: &str) -> String {
    let scheme_end = url.find("://").map_or(0, |index| index + 3);
    let authority_end = url[scheme_end..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |index| scheme_end + index);
    let authority = &url[scheme_end..authority_end];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{}{host}", &url[..scheme_end])
}
