use std::{fs, path::PathBuf};

use serde_json::Value;

fn load(file: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/sources/github/captured")
        .join(file);
    serde_json::from_slice(&fs::read(path).expect("captured response must exist"))
        .expect("captured response must be JSON")
}

#[test]
fn captured_responses_match_their_documented_envelopes() {
    let manifest = load("manifest.json");
    assert_eq!(manifest["synthetic"], false);
    assert_eq!(manifest["public_data_only"], true);
    let entries = manifest["responses"].as_array().unwrap();
    assert!(entries.len() >= 9);
    for entry in entries {
        let body = load(entry["file"].as_str().unwrap());
        match entry["shape"].as_str().unwrap() {
            "array" => assert!(body.is_array()),
            "object" => assert!(body.is_object()),
            other => panic!("unsupported response shape: {other}"),
        }
        assert_eq!(entry["status"], 200);
        assert!(entry["endpoint"].as_str().unwrap().starts_with('/'));
    }
}

#[test]
fn repository_and_event_responses_are_public() {
    let repository = load("repository.json");
    assert_eq!(repository["full_name"], "iced-rs/iced");
    assert_eq!(repository["private"], false);
    for event in load("events.json").as_array().unwrap() {
        assert_eq!(event["public"], true);
        assert_eq!(event["repo"]["name"], "iced-rs/iced");
    }
}

#[test]
fn resource_lists_keep_the_native_response_shape() {
    assert!(load("pull-requests.json").is_array());
    assert!(load("issue-comments.json").is_array());
    assert!(load("workflow-runs.json")["workflow_runs"].is_array());
    // Keep the raw API names rather than inventing a common event wrapper.
    assert!(load("pull-request.json")["base"]["repo"].is_object());
    assert!(load("pull-request.json").get("payload").is_none());
}
