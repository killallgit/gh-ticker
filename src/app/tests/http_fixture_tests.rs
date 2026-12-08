use super::*;

async fn finish_request(app: &mut App, task: Task<Message>) -> usize {
    use iced::futures::StreamExt;
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return 0;
    };
    let mut outputs = 0;
    while let Some(action) = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
    {
        if let iced_runtime::Action::Output(Message::GithubReply {
            epoch,
            request,
            result,
        }) = action
        {
            assert_eq!(epoch, app.github_epoch);
            assert_eq!(request.endpoint, "/user");
            assert_eq!(result.as_ref().unwrap().status, 200);
            let _ = app.update(Message::GithubReply {
                epoch,
                request,
                result,
            });
            outputs += 1;
        } else {
            panic!("unexpected boot task action");
        }
    }
    outputs
}

#[tokio::test]
async fn injected_loopback_client_is_used_before_boot_and_survives_refresh() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "injected client never dispatched"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("fixture accept: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let mut bytes = [0; 1024];
                let n = stream.read(&mut bytes).unwrap();
                assert!(n > 0 && request.len() + n < 8192);
                request.extend_from_slice(&bytes[..n]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("GET /user HTTP/1.1\r\n"));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer fixture_token\r\n")
            );
            let body = r#"{"id":101,"login":"sample-alex"}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let client = GithubClient::loopback_fixture(address).unwrap();
    // Disposable archive only; no preference store, tray, window, audio or credentials.
    let (path, archive) = test_archive("http-injected-boot");
    let (mut app, task) = App::boot_with_github_client(
        Preferences {
            live_github: true,
            ..Default::default()
        },
        None,
        None,
        Some(archive),
        Some(client),
    );
    assert!(app.github_client.get().is_some());
    let cache = app.github_client.clone();
    assert_eq!(finish_request(&mut app, task).await, 1);
    let epoch = app.github_epoch;
    let _ = app.update(Message::RefreshGithub);
    app.refresh_due = Some(Instant::now() - Duration::from_millis(1));
    let tick = app.update(Message::Tick);
    assert_ne!(app.github_epoch, epoch); // Actually ran cancellation + refresh.
    assert!(Arc::ptr_eq(&cache, &app.github_client));
    assert!(app.github_client.get().is_some());
    let mut replies = finish_request(&mut app, tick).await;
    if replies == 0 {
        // Retain physical pacing without making the headless test sleep.
        let now = Clock::now();
        let task = app.poll_github_at(Clock {
            monotonic: now.monotonic + Duration::from_secs(2),
            wall: now.wall + Duration::from_secs(2),
        });
        replies += finish_request(&mut app, task).await;
    }
    assert_eq!(replies, 1);
    server.join().unwrap();
    assert!(app.window.is_none());
    assert!(!app.sound_playing);
    drop(app);
    std::fs::remove_file(path).unwrap();
}

// Cross-language seam proof is opt-in only because ordinary Rust gates must not
// require a Python installation. All traffic remains loopback; no GUI or keyring.
#[tokio::test]
#[ignore = "requires python3; explicit headless Python HTTP / real App integration"]
async fn python_fixture_http_drives_real_app_through_durable_branch_changes() {
    use iced::futures::StreamExt;
    use std::io::{BufRead, Read};
    use std::process::{Child, Command, Stdio};

    struct Fixture {
        child: Child,
        root: PathBuf,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            drop(self.child.stdin.take());
            if !matches!(self.child.try_wait(), Ok(Some(_))) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
    const SCRIPT: &str = r#"
import importlib.util, json, pathlib, sqlite3, sys
repo, root = map(pathlib.Path, sys.argv[1:])
spec = importlib.util.spec_from_file_location('fixture_e2e', repo / 'scripts/e2e_check.py')
e2e = importlib.util.module_from_spec(spec)
spec.loader.exec_module(e2e)
with e2e.fixture_http(root, {'GH_TICKER_UI_BURST': '1'}) as env:
    print(env['GH_TICKER_UI_HTTP_ADDR'], flush=True)
    sys.stdin.read()
with sqlite3.connect(root / 'archive.sqlite3') as connection:
    requests = e2e.records(root / 'requests.jsonl')
    e2e.check_graphql_archive(connection, requests, 'burst', (201, 202))
    changes = e2e.check_branch_observations(connection, requests, 'burst', (201, 202))
    end = connection.execute('SELECT MAX(ROWID) FROM resource_committed_snapshots').fetchone()[0]
    e2e.check_quiet_snapshots(connection, 0, end, (201, 202), expected_changes=changes)
print('verified physical receipts, all quiet first streams and final branch states', flush=True)
"#;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "gh-ticker-http-seam-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir(&root).unwrap();
    for name in ["events.json", "events-other.json"] {
        std::fs::write(root.join(name), "[]").unwrap();
    }
    let child = Command::new("python3")
        .args(["-u", "-c", SCRIPT, env!("CARGO_MANIFEST_DIR")])
        .arg(&root)
        .env_remove("GH_TICKER_TOKEN")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut fixture = Fixture { child, root };
    let mut output = std::io::BufReader::new(fixture.child.stdout.take().unwrap());
    let mut address = String::new();
    assert!(
        output.read_line(&mut address).unwrap() > 0,
        "Python fixture failed to start"
    );
    let client = GithubClient::loopback_fixture(address.trim().parse().unwrap()).unwrap();
    let path = fixture.root.join("archive.sqlite3");
    let archive = Arc::new(Mutex::new(EventArchive::open(&path).unwrap()));
    let preferences = Preferences {
        live_github: true,
        poll_interval: PollInterval::try_from(15).unwrap(),
        ..Default::default()
    };
    let (mut app, boot) =
        App::boot_with_github_client(preferences, None, None, Some(archive), Some(client));
    let base = Clock::now();
    let mut tasks = VecDeque::from([boot]);
    let mut physical_graphql = 0;
    for second in 0..80 {
        while let Some(task) = tasks.pop_front() {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                continue;
            };
            while let Some(action) = tokio::time::timeout(Duration::from_secs(5), stream.next())
                .await
                .unwrap()
            {
                let iced_runtime::Action::Output(message) = action else {
                    panic!("unexpected headless action")
                };
                match &message {
                    Message::GithubReply { result, .. } => {
                        assert!([200, 304].contains(&result.as_ref().unwrap().status));
                    }
                    Message::GraphqlReply {
                        result, dispatch, ..
                    } => {
                        assert_eq!(result.as_ref().unwrap().status, 200);
                        assert_eq!(dispatch.members.len(), 2);
                        physical_graphql += 1;
                    }
                    _ => panic!("unexpected headless message"),
                }
                tasks.push_back(app.update(message));
            }
        }
        if archive_count(&path, "resource_observation_history") == 6 {
            break;
        }
        // Advance dispatch time only. This proves integration/state, not native
        // wall-clock pacing (which has independent scheduler/harness assertions).
        tasks.push_back(app.poll_github_at(Clock {
            monotonic: base.monotonic + Duration::from_secs(second * 2 + 2),
            wall: base.wall + Duration::from_secs(second * 2 + 2),
        }));
    }
    assert_eq!(archive_count(&path, "resource_observation_history"), 6);
    assert_eq!(physical_graphql, 2);
    assert_eq!(archive_count(&path, "github_graphql_receipts"), 2);
    assert!(!app.sound_playing);
    let connection = rusqlite::Connection::open(&path).unwrap();
    let observations: Vec<String> = connection
        .prepare("SELECT observation_json FROM resource_observation_history")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for value in observations {
        let value: serde_json::Value = serde_json::from_str(&value).unwrap();
        assert_eq!(value["raw"]["commit"]["sha"], "b".repeat(40));
        assert!(ids.insert(value["id"].as_str().unwrap().to_owned()));
    }
    let commits: Vec<String> = connection
        .prepare("SELECT observations_json FROM resource_committed_snapshots WHERE baseline=0")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(commits.len(), 2);
    let mut committed = std::collections::BTreeSet::new();
    for value in commits {
        let members: Vec<String> = serde_json::from_str(&value).unwrap();
        assert_eq!(members.len(), 3);
        for id in members {
            assert!(committed.insert(id));
        }
    }
    assert_eq!(ids, committed);
    drop((app, connection));
    drop(fixture.child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = fixture.child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "Python fixture cleanup stalled");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let mut remainder = String::new();
    output.read_to_string(&mut remainder).unwrap();
    assert!(
        status.success(),
        "Python archive validators rejected real App output"
    );
    assert!(remainder.contains("verified physical receipts"));
}
