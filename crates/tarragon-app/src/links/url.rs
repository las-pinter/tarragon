//! The paste-side link text: what counts as a link, and what a log may say.

/// The longest link text a paste accepts.
const MAX_URL_BYTES: usize = 8 * 1024;

/// The http(s) link in pasted `text`, or none for anything else.
#[must_use]
pub fn image_url(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.len() > MAX_URL_BYTES || text.chars().any(char::is_whitespace) {
        return None;
    }
    let https = text
        .as_bytes()
        .get(..8)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"https://"));
    let http = text
        .as_bytes()
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"http://"));
    let scheme = if https {
        8
    } else if http {
        7
    } else {
        return None;
    };
    let authority = text[scheme..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    (!authority.is_empty()).then_some(text)
}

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
