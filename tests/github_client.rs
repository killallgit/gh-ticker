#[allow(dead_code)] // This isolated transport copy does not load the credential-store layer.
#[path = "../src/sources/github/client.rs"]
mod client;

use client::{Error, GithubClient, Response, Token};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};

#[test]
fn parses_fixture_headers_and_preserves_binary_body() {
    let r = Response::parse(b"HTTP/2.0 200 OK\r\nETag: abc\r\n\r\n\0\xff\r\n").unwrap();
    assert_eq!(r.header("ETAG"), Some("abc"));
    assert_eq!(r.body, b"\0\xff\r\n");
    for bytes in [
        &b""[..],
        b"HTTP/no 200 OK\n\n",
        b"HTTP/1.1 600 Nope\n\n",
        b"HTTP/1.1 200 OK\nMissing-Colon\n\n",
        b"HTTP/1.1 200 OK\nX: secret\rInjected: yes\n\n",
    ] {
        assert_eq!(
            Response::parse(bytes).unwrap_err(),
            Error::MalformedResponse
        );
    }
}

#[test]
fn token_boundary_is_strict_and_debug_is_redacted() {
    for value in ["", "a b", "a\nb", "a\rb", "a\0", "é", "Bearer abc"] {
        assert_eq!(Token::parse(value).unwrap_err(), Error::InvalidToken);
    }
    let token = Token::parse("fixture_token").unwrap();
    assert!(!format!("{token:?}").contains("fixture_token"));
    let client = GithubClient::new(token).unwrap();
    assert!(!format!("{client:?}").contains("fixture_token"));
}

// Loopback HTTP only. The production client has no origin override.
fn server(
    response: Vec<u8>,
    delay: Duration,
) -> (
    GithubClient,
    mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    server_with(response, delay, |address| {
        GithubClient::for_test(format!("http://{address}"), Duration::from_millis(150))
    })
}

fn server_with(
    response: Vec<u8>,
    delay: Duration,
    make_client: impl FnOnce(std::net::SocketAddr) -> GithubClient,
) -> (
    GithubClient,
    mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = socket.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut input = Vec::new();
        let mut buf = [0; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            input.extend_from_slice(&buf[..n]);
            if let Some(end) = input.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&input[..end]).to_ascii_lowercase();
                let len = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                if input.len() >= end + 4 + len {
                    break;
                }
            }
        }
        let _ = sender.send(String::from_utf8(input).unwrap());
        std::thread::sleep(delay);
        let _ = stream.write_all(&response);
    });
    (make_client(address), receiver, handle)
}

#[tokio::test]
async fn invalid_inputs_rejected_without_network() {
    let c = GithubClient::new(Token::parse("fixture_token").unwrap()).unwrap();
    for endpoint in [
        "",
        "repos/a",
        "//example.com/a",
        "https://example.com/a",
        "/a b",
        "/a\nb",
        "/{owner}",
        "/a/../b",
        "/./a",
        "/a\\b",
        "/%2f%2fexample.com",
        "/a#b",
    ] {
        assert_eq!(
            c.get(endpoint, None).await.unwrap_err(),
            Error::InvalidEndpoint
        );
    }
    for etag in ["a\rb", "a\nb", "a\0b", "a\tb", "a\u{7f}b"] {
        assert_eq!(
            c.get("/user", Some(etag)).await.unwrap_err(),
            Error::InvalidHeader
        );
    }
}

#[tokio::test]
async fn direct_get_has_headers_and_preserves_error_responses() {
    for status in [200, 304, 401, 403, 451, 503] {
        let body = if status == 304 { "" } else { "body" };
        let (client, request, handle) = server(format!("HTTP/1.1 {status} Status\r\nContent-Length: {}\r\nETag: abc\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes(), Duration::ZERO);
        let result = client
            .get("/user?per_page=100", Some("\"tag\""))
            .await
            .unwrap();
        assert_eq!(result.status, status);
        assert_eq!(result.body, body.as_bytes());
        let request = request.recv().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /user?per_page=100 http/1.1"));
        assert!(request.contains("authorization: bearer fixture_token"));
        assert!(request.contains("if-none-match: \"tag\""));
        assert!(request.contains("x-github-api-version: 2022-11-28"));
        handle.join().unwrap();
    }
}

#[tokio::test]
async fn graphql_posts_read_query_without_secret_in_body() {
    let (client, request, handle) = server(
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".to_vec(),
        Duration::ZERO,
    );
    client
        .graphql("query { rateLimit { cost } }")
        .await
        .unwrap();
    let request = request.recv().unwrap();
    assert!(request.starts_with("POST /graphql HTTP/1.1"));
    let body = request.split("\r\n\r\n").nth(1).unwrap();
    assert!(!body.contains("fixture_token"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap()["query"],
        "query { rateLimit { cost } }"
    );
    handle.join().unwrap();
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let (client, _, handle) = server(
        b"HTTP/1.1 302 Found\r\nLocation: https://example.invalid/\r\nContent-Length: 0\r\n\r\n"
            .to_vec(),
        Duration::ZERO,
    );
    assert_eq!(client.get("/user", None).await.unwrap().status, 302);
    handle.join().unwrap();
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn explicit_fixture_transport_is_loopback_only_with_fixed_credentials_and_no_redirects() {
    for address in ["0.0.0.0:1234", "192.0.2.1:1234", "[::]:1234", "127.0.0.1:0"] {
        assert_eq!(
            GithubClient::loopback_fixture(address.parse().unwrap()).unwrap_err(),
            Error::InvalidEndpoint
        );
    }
    for graphql in [false, true] {
        let (client, request, handle) = server_with(
            b"HTTP/1.1 302 Found\r\nLocation: https://example.invalid/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            Duration::ZERO,
            |address| GithubClient::loopback_fixture(address).unwrap(),
        );
        let response = if graphql {
            client
                .graphql("query BranchInventories { rateLimit { cost } }")
                .await
        } else {
            client.get("/user", Some("fixture-etag")).await
        }
        .unwrap();
        assert_eq!(response.status, 302);
        let input = request.recv_timeout(Duration::from_secs(2)).unwrap();
        let lower = input.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer fixture_token\r\n"));
        assert!(input.starts_with(if graphql {
            "POST /graphql HTTP/1.1"
        } else {
            "GET /user HTTP/1.1"
        }));
        if graphql {
            assert!(input.contains("query BranchInventories"));
        } else {
            assert!(lower.contains("if-none-match: fixture-etag\r\n"));
        }
        handle.join().unwrap();
    }
}

#[tokio::test]
async fn timeout_and_bounded_body_errors_are_sanitized() {
    for (response, delay, expected) in [
        (
            b"HTTP/1.1 200 OK\r\nContent-Length: 16777217\r\n\r\n".to_vec(),
            Duration::ZERO,
            Error::OutputTooLarge,
        ),
        (Vec::new(), Duration::from_millis(300), Error::Timeout),
        (
            b"not HTTP secret".to_vec(),
            Duration::ZERO,
            Error::Transport,
        ),
    ] {
        let (client, _, handle) = server(response, delay);
        let error = client.get("/user", None).await.unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error:?} {error}").contains("secret"));
        handle.join().unwrap();
    }
}
