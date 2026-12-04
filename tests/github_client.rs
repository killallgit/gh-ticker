#[path = "../src/sources/github/client.rs"]
mod client;

use client::{Error, GhClient, Response};
use std::time::Duration;

#[test]
fn parses_crlf_headers_and_preserves_binary_body() {
    let response = Response::parse(
        b"HTTP/2.0 200 OK\r\nETag: \"abc\"\r\nX-RateLimit-Remaining: 42\r\n\r\n\0\xff\r\n",
    )
    .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.header("ETAG"), Some("\"abc\""));
    assert_eq!(response.headers.get("x-ratelimit-remaining").unwrap(), "42");
    assert_eq!(response.body, b"\0\xff\r\n");
    assert_eq!(response.header("absent"), None);
}

#[test]
fn parses_lf_and_empty_body() {
    let response = Response::parse(b"HTTP/1.1 304 Not Modified\nETag: abc\n\n").unwrap();
    assert_eq!(response.status, 304);
    assert!(response.body.is_empty());
}

#[test]
fn rejects_malformed_responses() {
    for bytes in [
        &b""[..],
        b"not HTTP\n\n",
        b"HTTP/1.1 099 Nope\n\n",
        b"HTTP/1.1 600 Nope\n\n",
        b"HTTP/1.1 20 OK\n\n",
        b"HTTP/1.1 2000 OK\n\n",
        b"HTTP/no 200 OK\n\n",
        b"HTTP/1.1 200 OK\n",
        b"HTTP/1.1 200 OK\nBad header: value\n\n",
        b"HTTP/1.1 200 OK\nMissing-Colon\n\n",
        b"HTTP/1.1 200 OK\nX: secret\rInjected: yes\n\n",
        b"HTTP/1.1 200 OK\nX: \0\n\n",
    ] {
        assert_eq!(
            Response::parse(bytes).unwrap_err(),
            Error::MalformedResponse
        );
    }
}

#[tokio::test]
async fn rejects_invalid_inputs_before_spawning() {
    let client = GhClient::default().with_executable("/nonexistent/gh-client-test".into());
    for endpoint in [
        "",
        "repos/a",
        "//github.com/a",
        "https://github.com/a",
        "/a b",
        "/a\nb",
        "/{owner}",
        "/a/../b",
        "/./a",
        "/a\0b",
    ] {
        assert_eq!(
            client.get(endpoint, None).await.unwrap_err(),
            Error::InvalidEndpoint
        );
    }
    for etag in ["a\rb", "a\nb", "a\0b", "a\tb", "a\u{7f}b"] {
        assert_eq!(
            client.get("/notifications", Some(etag)).await.unwrap_err(),
            Error::InvalidHeader
        );
    }
}

#[tokio::test]
async fn missing_executable_is_typed_and_sanitized() {
    let error = GhClient::default()
        .with_executable("/nonexistent/gh-client-test-secret".into())
        .get("/notifications", None)
        .await
        .unwrap_err();
    assert_eq!(error, Error::MissingGh);
    assert!(!error.to_string().contains("secret"));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fake {
        directory: PathBuf,
        executable: PathBuf,
    }

    impl Fake {
        fn new(script: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "gh-client-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&directory).unwrap();
            let executable = directory.join("gh");
            fs::write(&executable, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            Self {
                directory,
                executable,
            }
        }

        fn client(&self) -> GhClient {
            GhClient::default()
                .with_executable(self.executable.clone())
                .with_timeout(Duration::from_secs(5))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[tokio::test]
    async fn exact_read_only_argv_environment_and_null_stdin() {
        let fake = Fake::new(
            r#"
if read -r line; then exit 1; fi
printf 'HTTP/2.0 200 OK\n\n'
printf '%s\n' "$@"
printf 'env:%s|%s|%s|%s' "$GH_PROMPT_DISABLED" "$GH_DEBUG" "$NO_COLOR" "$GH_PAGER"
"#,
        );
        let response = fake
            .client()
            .get(
                "/repos/owner/repo/issues?state=open&per_page=10",
                Some("\"etag\""),
            )
            .await
            .unwrap();
        assert_eq!(
            String::from_utf8(response.body).unwrap(),
            concat!(
                "api\n--hostname\ngithub.com\n--method\nGET\n--include\n",
                "-H\nAccept:application/vnd.github+json\n-H\nX-GitHub-Api-Version:2022-11-28\n",
                "-H\nIf-None-Match:\"etag\"\n/repos/owner/repo/issues?state=open&per_page=10\n",
                "env:1||1|cat"
            )
        );
    }

    #[tokio::test]
    async fn returns_http_errors_and_304_even_on_nonzero_exit() {
        for status in [304, 403] {
            let fake = Fake::new(&format!(
                "printf 'HTTP/2.0 {status} Status\\nETag: abc\\n\\nbody'\nprintf 'private stderr' >&2\nexit 1"
            ));
            let response = fake.client().get("/notifications", None).await.unwrap();
            assert_eq!(response.status, status);
            assert_eq!(response.body, b"body");
        }
    }

    #[tokio::test]
    async fn failure_without_http_is_sanitized_transport_error() {
        let fake = Fake::new("printf 'secret stdout'; printf 'secret stderr' >&2; exit 1");
        let error = fake.client().get("/notifications", None).await.unwrap_err();
        assert_eq!(error, Error::Transport);
        assert!(!format!("{error:?} {error}").contains("secret"));
    }

    #[tokio::test]
    async fn successful_exit_with_bad_http_is_malformed() {
        let fake = Fake::new("printf 'not HTTP'");
        assert_eq!(
            fake.client().get("/notifications", None).await.unwrap_err(),
            Error::MalformedResponse
        );
    }

    #[tokio::test]
    async fn timeout_kills_and_reaps_child() {
        let fake = Fake::new("printf '%s' \"$$\" > \"$0.pid\"; exec sleep 30");
        let error = fake
            .client()
            .with_timeout(Duration::from_secs(2))
            .get("/notifications", None)
            .await
            .unwrap_err();
        assert_eq!(error, Error::Timeout);
        let pid = fs::read_to_string(fake.executable.with_extension("pid")).unwrap();
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "timed-out child still exists");
    }

    #[tokio::test]
    async fn bounds_both_output_streams() {
        for script in [
            "exec head -c 16777217 /dev/zero",
            "exec head -c 65537 /dev/zero >&2",
        ] {
            let fake = Fake::new(script);
            assert_eq!(
                fake.client().get("/notifications", None).await.unwrap_err(),
                Error::OutputTooLarge
            );
        }
    }

    #[tokio::test]
    async fn drains_both_streams_without_deadlock() {
        let fake = Fake::new(
            "printf 'HTTP/2.0 200 OK\\n\\n'; head -c 131072 /dev/zero; head -c 65536 /dev/zero >&2",
        );
        let response = fake.client().get("/notifications", None).await.unwrap();
        assert_eq!(response.body.len(), 131072);
    }
}
