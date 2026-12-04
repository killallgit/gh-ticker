use std::{fs, path::PathBuf};

use serde_json::Value;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/sources/github")
}

fn load(path: &str) -> Value {
    let bytes = fs::read(root().join(path)).expect("inventory fixture must exist");
    serde_json::from_slice(&bytes).expect("inventory fixture must be valid JSON")
}

#[test]
fn inventory_covers_feed_resources_and_webhook_shapes() {
    let inventory = load("manifest.json");
    let entries = inventory["fixtures"].as_array().unwrap();
    for family in [
        "events", "pulls", "issues", "actions", "commits", "webhooks",
    ] {
        assert!(entries.iter().any(|entry| {
            entry["file"]
                .as_str()
                .unwrap()
                .starts_with(&format!("{family}/"))
        }));
    }
}

#[test]
fn every_documented_fixture_has_its_source_specific_fields() {
    let inventory = load("manifest.json");
    for entry in inventory["fixtures"].as_array().unwrap() {
        let name = entry["file"].as_str().unwrap();
        let fixture = load(name);
        assert!(
            entry["documentation"]
                .as_str()
                .unwrap()
                .starts_with("https://docs.github.com/")
        );
        assert!(!entry["origin"].as_str().unwrap().is_empty());
        for pointer in entry["fields"].as_array().unwrap() {
            let pointer = pointer.as_str().unwrap();
            assert!(
                fixture.pointer(pointer).is_some(),
                "{name} missing {pointer}"
            );
        }
    }
}

#[test]
fn repository_identity_is_not_forced_into_one_object_shape() {
    let feed = load("events/push.json");
    let pull = load("pulls/pull-request.json");
    let run = load("actions/workflow-run.json");
    let comment = load("issues/comment.json");
    assert_eq!(feed["repo"]["name"], "sample-org/widget-api");
    assert_eq!(pull["base"]["repo"]["full_name"], "sample-org/widget-api");
    assert_eq!(run["repository"]["full_name"], "sample-org/widget-api");
    // A comment resource must inherit its repository from the collection request.
    assert!(comment.get("repository").is_none());
}

#[test]
fn push_feed_and_webhook_are_distinct_payloads() {
    let feed = load("events/push.json");
    let webhook = load("webhooks/push.json");
    assert_eq!(feed["type"], "PushEvent");
    assert_eq!(feed["payload"]["ref"], webhook["ref"]);
    assert!(feed["payload"].get("title").is_none());
    assert!(feed["payload"].get("commits").is_none());
    assert!(webhook["commits"].is_array());
    assert!(webhook.get("payload").is_none());
}
