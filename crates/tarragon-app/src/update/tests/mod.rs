//! Tests against a server on this computer.

#[cfg(target_os = "linux")]
pub(crate) mod apply;
#[cfg(target_os = "linux")]
mod script;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};

use super::{Source, UpdateError, Version};

/// One answer of the server.
#[derive(Clone)]
pub(crate) struct Answer {
    body: Vec<u8>,
    /// The size the header promises.
    promised: usize,
}

impl Answer {
    pub(crate) fn whole(body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        Self {
            promised: body.len(),
            body,
        }
    }
}

/// Serve `answers` by path until the test process ends.
pub(crate) fn serve(answers: HashMap<String, Answer>) -> Source {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind a local port");
    let port = listener.local_addr().expect("the address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A client that leaves early is no fault of the server.
            let _ = answer(stream, &answers);
        }
    });
    Source::local(&format!("http://127.0.0.1:{port}")).expect("a local source")
}

fn answer(mut stream: TcpStream, answers: &HashMap<String, Answer>) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    while lines
        .next()
        .transpose()?
        .is_some_and(|line| !line.is_empty())
    {}
    let path = first.split(' ').nth(1).unwrap_or_default();
    let missing = Answer::whole("no such file");
    let (status, found) = answers
        .get(path)
        .map_or(("404 Not Found", &missing), |found| ("200 OK", found));
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        found.promised
    )?;
    stream.write_all(&found.body)
}

/// A server whose latest release is described by `json`.
fn latest(json: &str) -> Result<Version, UpdateError> {
    serve(HashMap::from([(
        "/releases/latest".to_owned(),
        Answer::whole(json),
    )]))
    .latest()
}

#[test]
fn the_latest_version_comes_from_the_tag() {
    let version = latest(r#"{"tag_name":"v1.12.3","name":"Tarragon 9.9.9"}"#).expect("a version");
    assert_eq!(version.to_string(), "1.12.3");
}

#[test]
fn an_answer_without_a_plain_version_is_refused() {
    for json in [
        "not json",
        "{}",
        r#"{"tag_name":"1.0.0"}"#,
        r#"{"tag_name":"v1.0.0/../../x"}"#,
    ] {
        let error = latest(json).expect_err(json);
        assert!(matches!(error, UpdateError::Answer(_)), "{json}: {error}");
    }
}

#[test]
fn versions_compare_by_number() {
    let read = |text: &str| text.parse::<Version>().expect(text);
    assert!(read("0.10.0") > read("0.9.9"));
    assert!(read("1.0.0") > read("0.99.99"));
}

#[test]
fn text_that_is_not_three_plain_numbers_is_no_version() {
    for text in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1.2.x",
        "+1.2.3",
        "1.2.3-rc1",
        "1..3",
        " 1.2.3",
    ] {
        assert!(text.parse::<Version>().is_err(), "{text:?}");
    }
}

#[test]
fn only_this_computer_can_replace_the_download_server() {
    for url in [
        "https://example.com",
        "http://127.0.0.1:80@example.com",
        "http://127.0.0.1:80/path",
        "http://127.0.0.10:80",
        "http://localhost:80",
    ] {
        assert_eq!(Source::local(url), None, "{url}");
    }
    assert!(Source::local("http://127.0.0.1:8080/").is_some());
}
