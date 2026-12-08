//! Opt-in real GitHub API check. No app/window modules, token output, or disk captures.
use std::{
    error::Error,
    io,
    time::{Duration, SystemTime},
};

use gh_ticker::sources::github::{
    Actor, FeedEvent, Repository, credentials::load_client, live::request_delay,
};

fn main() -> Result<(), Box<dyn Error>> {
    if std::env::args().skip(1).collect::<Vec<_>>() != ["--live"] {
        eprintln!(
            "Use --live to check the configured GitHub token, one repository-list page, and a public event feed. No UI is launched or account data saved."
        );
        return Ok(());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(check())
}

async fn check() -> Result<(), Box<dyn Error>> {
    let client = load_client()?;
    for (index, endpoint) in [
        "/user",
        "/user/repos?per_page=1",
        "/repos/iced-rs/iced/events?per_page=100",
    ]
    .iter()
    .enumerate()
    {
        let response = client.get(endpoint, None).await?;
        if response.status != 200 {
            return Err(io::Error::other(format!("GitHub HTTP {}; check token authentication, permissions, or rate limits. No response body logged.", response.status)).into());
        }
        match index {
            0 => {
                let _: Actor = serde_json::from_slice(&response.body).map_err(|_| {
                    io::Error::other("Unexpected account response; body not logged")
                })?;
                println!("Account access: OK (identity not printed)");
            }
            1 => {
                let repositories: Vec<Repository> = serde_json::from_slice(&response.body)
                    .map_err(|_| {
                        io::Error::other("Unexpected repository response; body not logged")
                    })?;
                println!(
                    "Repository discovery: OK ({} records on limited test page; names not printed)",
                    repositories.len()
                );
            }
            _ => {
                let raw: Vec<serde_json::Value> = serde_json::from_slice(&response.body)
                    .map_err(|_| io::Error::other("Unexpected event response; body not logged"))?;
                let events = raw
                    .into_iter()
                    .map(FeedEvent::from_value)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| {
                        io::Error::other("Unexpected event envelope; payload not logged")
                    })?;
                println!(
                    "Public event feed: OK ({} valid events; payloads not printed)",
                    events.len()
                );
                println!(
                    "Conditional-request ETag available: {}",
                    response.header("etag").is_some()
                );
            }
        }
        if index < 2 {
            let delay = request_delay(&response, SystemTime::now());
            if delay > Duration::from_secs(5) {
                return Err(io::Error::other("Rate budget requires a longer wait; stopped before making additional requests.").into());
            }
            tokio::time::sleep(delay).await;
        }
    }
    Ok(())
}
