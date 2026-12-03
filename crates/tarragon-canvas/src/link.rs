//! What counts as an image link on a board.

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

#[cfg(test)]
mod tests {
    use super::image_url;

    #[test]
    fn a_link_is_an_http_url_and_nothing_else() {
        assert_eq!(
            image_url("https://example.com/a.png"),
            Some("https://example.com/a.png")
        );
        assert_eq!(
            image_url("  HTTP://example.com/a.png \n"),
            Some("HTTP://example.com/a.png")
        );
        assert_eq!(image_url("http://example.com"), Some("http://example.com"));
        assert_eq!(image_url("ftp://example.com/a.png"), None);
        assert_eq!(image_url("https://"), None);
        assert_eq!(image_url("https://?token=secret"), None);
        assert_eq!(image_url("https:///a.png"), None);
        assert_eq!(image_url("https://#frag"), None);
        assert_eq!(image_url("https://example.com/a b.png"), None);
        assert_eq!(image_url("https://example.com/\na.png"), None);
        assert_eq!(image_url("example.com/a.png"), None);
        assert_eq!(image_url(""), None);
        assert_eq!(image_url(&format!("https://e/{}", "a".repeat(9000))), None);
    }
}
