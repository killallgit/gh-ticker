use gh_ticker::sources::github::{
    ActivityRecord, FeedEvent, MixedHistoryCursor, ResourceChange, ResourceCommit, ResourceError,
    ResourceKind as K, ResourceObservation, ResourceReceipt, ResourceScope, ResourceSnapshot,
    resources::parse,
};
use serde_json::{Value, json};

fn scope() -> ResourceScope {
    ResourceScope::new("github.com", 7, 197081291, "iced-rs/iced").unwrap()
}
fn fixture(k: K) -> Vec<u8> {
    let name = match k {
        K::Branches => "branches",
        K::PullRequests => "pull-requests",
        K::Issues => "issues",
        K::IssueComments => "issue-comments",
        K::ReviewComments => "review-comments",
        K::WorkflowRuns => "workflow-runs",
        K::Releases => "releases",
    };
    std::fs::read(format!(
        "{}/fixtures/sources/github/resources/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn one(k: K) -> Value {
    parse(k, &fixture(k)).unwrap().remove(0).raw
}
fn parse_one(
    k: K,
    v: Value,
) -> gh_ticker::sources::github::ResourceResult<Vec<gh_ticker::sources::github::ResourceRecord>> {
    let body = if k == K::WorkflowRuns {
        json!({"workflow_runs":[v]})
    } else {
        json!([v])
    };
    parse(k, &serde_json::to_vec(&body).unwrap())
}
#[test]
fn seven_native_kinds_preserve_unknowns_and_have_deterministic_versions() {
    assert_eq!(K::ALL.len(), 7);
    for k in K::ALL {
        let records = parse(k, &fixture(k)).unwrap();
        assert!(!records.is_empty(), "{k:?}");
        for r in records {
            assert!(!r.key.is_empty());
            assert!(!r.label.is_empty());
            let mut native = r.raw.clone();
            native["future_unknown"] = json!({"actor":null,"x":[1,2]});
            let again = parse_one(k, native.clone()).unwrap().remove(0);
            assert_eq!(again.raw, native);
            assert_eq!(again.version, r.version);
            assert!(r.version.starts_with("v1:sha256:"));
            assert_eq!(r.version.len(), 74);
            assert!(
                r.version[10..]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
    }
}
#[test]
fn issue_collection_skips_pr_representations_and_review_comments_are_not_reviews() {
    let raw: Vec<Value> = serde_json::from_slice(&fixture(K::Issues)).unwrap();
    assert!(raw[0].get("pull_request").is_some());
    let rows = parse(K::Issues, &fixture(K::Issues)).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].raw.get("pull_request").is_none());
    assert!(
        K::ReviewComments
            .endpoint(&scope(), 1)
            .unwrap()
            .contains("pulls/comments?")
    );
    let reviews = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/sources/github/captured/reviews.json"
    ))
    .unwrap();
    assert!(parse(K::ReviewComments, &reviews).is_err());
}
#[test]
fn strict_shapes_required_fields_wrong_types_and_timestamps() {
    for k in K::ALL {
        assert!(matches!(parse(k, b"bad"), Err(ResourceError::Json(_))));
        assert!(matches!(parse(k, b"{}"), Err(ResourceError::Shape { .. })));
        assert!(parse_one(k, json!(null)).is_err());
        let required = match k {
            K::Branches => vec!["name", "commit"],
            K::PullRequests | K::Issues => {
                vec!["id", "number", "title", "state", "created_at", "updated_at"]
            }
            K::WorkflowRuns => vec![
                "id",
                "run_number",
                "workflow_id",
                "status",
                "created_at",
                "updated_at",
            ],
            K::Releases => vec!["id", "tag_name", "draft", "prerelease", "created_at"],
            _ => vec!["id", "created_at", "updated_at"],
        };
        for field in required {
            let mut v = one(k);
            v.as_object_mut().unwrap().remove(field);
            assert!(
                matches!(parse_one(k, v), Err(ResourceError::Field { .. })),
                "{k:?} missing {field}"
            );
            let mut v = one(k);
            v[field] = json!([]);
            assert!(parse_one(k, v).is_err(), "{k:?} wrong {field}");
        }
        if k != K::Branches {
            for time in ["yesterday", "2026-02-30T00:00:00Z", "2026-01-01"] {
                let mut v = one(k);
                v["created_at"] = json!(time);
                assert!(parse_one(k, v).is_err());
            }
            let mut v = one(k);
            v["id"] = json!(0);
            assert!(parse_one(k, v).is_err());
        }
    }
    let mut v = one(K::Issues);
    v["state"] = json!("merged");
    assert!(parse_one(K::Issues, v).is_err());
    let mut v = one(K::WorkflowRuns);
    v["status"] = json!("invented");
    assert!(parse_one(K::WorkflowRuns, v).is_err());
    let mut v = one(K::PullRequests);
    v["head"] = json!(42);
    assert!(parse_one(K::PullRequests, v).is_err());
}
#[test]
fn nullable_optional_fields_and_missing_actors_are_not_fabricated() {
    for k in K::ALL.into_iter().filter(|k| *k != K::Branches) {
        let mut v = one(k);
        v.as_object_mut().unwrap().remove("user");
        v["actor"] = Value::Null;
        for field in [
            "body",
            "name",
            "closed_at",
            "merged_at",
            "published_at",
            "run_started_at",
            "conclusion",
        ] {
            v[field] = Value::Null;
        }
        assert!(parse_one(k, v).is_ok(), "{k:?}");
        let mut v = one(k);
        v["body"] = json!(42);
        assert!(parse_one(k, v).is_err());
    }
}
#[test]
fn timestamp_and_same_timestamp_content_changes_both_change_version() {
    for (k, field) in [
        (K::PullRequests, "title"),
        (K::Issues, "title"),
        (K::WorkflowRuns, "status"),
        (K::IssueComments, "body"),
        (K::ReviewComments, "body"),
        (K::Releases, "body"),
    ] {
        let v = one(k);
        let first = parse_one(k, v.clone()).unwrap().remove(0);
        let mut changed = v.clone();
        changed["updated_at"] = json!("2026-12-05T00:00:00Z");
        assert_ne!(first.version, parse_one(k, changed).unwrap()[0].version);
        let mut changed = v;
        changed[field] = json!(if field == "status" {
            "queued"
        } else {
            "changed content"
        });
        assert_ne!(first.version, parse_one(k, changed).unwrap()[0].version);
    }
    for field in ["tag_name", "draft", "published_at"] {
        let mut v = one(K::Releases);
        let old = parse_one(K::Releases, v.clone()).unwrap()[0]
            .version
            .clone();
        v[field] = match field {
            "draft" => json!(true),
            "published_at" => json!("2026-12-03T00:00:00Z"),
            _ => json!("v2"),
        };
        assert_ne!(old, parse_one(K::Releases, v).unwrap()[0].version);
    }
}
#[test]
fn release_publication_metadata_is_validated_without_relabeling_commit_time() {
    let mut raw = one(K::Releases);
    raw["created_at"] = json!("2020-01-01T00:00:00Z");
    raw["published_at"] = json!("2026-01-01T00:00:01Z");
    for draft in [false, true] {
        raw["draft"] = json!(draft);
        let record = parse_one(K::Releases, raw.clone()).unwrap().remove(0);
        assert_eq!(record.created_at.as_deref(), Some("2020-01-01T00:00:00Z"));
        assert_eq!(record.raw, raw);
        for publication in [json!(null), json!("2026-01-01T00:00:01Z")] {
            raw["published_at"] = publication;
            assert!(parse_one(K::Releases, raw.clone()).is_ok());
        }
        for invalid in [json!(42), json!("yesterday"), json!("2026-02-30T00:00:00Z")] {
            raw["published_at"] = invalid;
            assert!(
                matches!(parse_one(K::Releases, raw.clone()), Err(ResourceError::Field { field, .. }) if field == "/published_at")
            );
        }
        raw["published_at"] = json!("2026-01-01T00:00:01Z");
    }
}

#[test]
fn branch_versions_only_use_valid_git_sha() {
    let mut v = one(K::Branches);
    let old = parse_one(K::Branches, v.clone()).unwrap()[0]
        .version
        .clone();
    v["protected"] = json!(false);
    assert_eq!(old, parse_one(K::Branches, v.clone()).unwrap()[0].version);
    for sha in ["a".repeat(40), "b".repeat(64)] {
        v["commit"]["sha"] = json!(sha);
        assert!(parse_one(K::Branches, v.clone()).is_ok());
    }
    for sha in ["a".repeat(39), "g".repeat(40), "a".repeat(65), "".into()] {
        v["commit"]["sha"] = json!(sha);
        assert!(parse_one(K::Branches, v.clone()).is_err());
    }
}
#[test]
fn scope_and_endpoint_paths_are_safe_and_bounded() {
    for name in [
        "a/b/c", "../repo", "a/..", "a/b?x=y", "a/b%2fc", "a/b#x", "/b", "a/", "a b/c", "a/é",
    ] {
        assert!(
            ResourceScope::new("github.com", 1, 2, name).is_err(),
            "{name}"
        );
    }
    assert!(ResourceScope::new("evil.test", 1, 2, "a/b").is_err());
    assert!(ResourceScope::new("github.com", 0, 2, "a/b").is_err());
    assert!(ResourceScope::new("github.com", 1, 0, "a/b").is_err());
    for k in K::ALL {
        let endpoint = k.endpoint(&scope(), 1).unwrap();
        assert!(endpoint.starts_with("/repositories/197081291/"));
        assert!(endpoint.contains("per_page=100&page=1"));
        assert!(k.endpoint(&scope(), 0).is_err());
        assert!(k.endpoint(&scope(), 4).is_err());
        assert_eq!(k.endpoint(&scope(), 2).is_ok(), k == K::Branches);
    }
    assert!(K::Branches.endpoint(&scope(), 3).is_ok());
    let mut wire = serde_json::to_value(scope()).unwrap();
    wire["host"] = json!("other");
    assert!(serde_json::from_value::<ResourceScope>(wire).is_err());
}
fn observation(k: K) -> ResourceObservation {
    let record = parse(k, &fixture(k)).unwrap().remove(0);
    ResourceObservation {
        id: "observation-1".into(),
        scope: scope(),
        kind: k,
        key: record.key,
        label: record.label,
        observed_at: "2026-12-05T01:00:00Z".into(),
        source_updated_at: record.updated_at,
        change: ResourceChange::Changed,
        raw: record.raw,
    }
}
#[test]
fn activity_is_truthful_and_legacy_event_presentation_is_preserved() {
    for k in K::ALL {
        let r = observation(k);
        let a = ActivityRecord::Resource(r.clone());
        assert!(a.actor().is_none());
        assert!(a.occurred_at().is_none());
        assert_eq!(a.source_updated_at(), r.source_updated_at.as_deref());
        assert_eq!(a.action(), Some("observed"));
        assert_eq!(a.repository_id(), scope().repository_id);
        assert_eq!(a.repository_name(), "iced-rs/iced");
        assert_eq!(a.id(), r.id);
        assert_eq!(a.sort_at(), r.observed_at);
        assert_eq!(a.raw(), &r.raw);
        assert!(a.kind().ends_with("Observation"));
        assert!(a.title().contains("observed changed"));
        assert!(a.search_label().contains(&r.label));
        assert!(a.matches_text("iced-rs/iced"));
        assert_eq!(a.legacy_filter_kind().is_none(), k == K::WorkflowRuns);
        let encoded = serde_json::to_vec(&r).unwrap();
        assert_eq!(
            serde_json::from_slice::<ResourceObservation>(&encoded).unwrap(),
            r
        );
    }
    let e=FeedEvent::from_value(json!({"id":"1","type":"PushEvent","actor":{"id":2,"login":"public"},"repo":{"id":3,"name":"a/b"},"created_at":"2026-12-01T00:00:00Z","payload":{"ref":"refs/heads/main"}})).unwrap();
    let a = ActivityRecord::Event(e.clone());
    assert_eq!(a.title(), e.title());
    assert_eq!(a.actor().unwrap().login, "public");
    assert_eq!(a.occurred_at(), Some(e.created_at()));
    assert_eq!(a.sort_at(), e.created_at());
    assert_eq!(a.raw(), e.raw());
    assert_eq!(a.legacy_filter_kind(), Some("PushEvent"));
}
#[test]
fn receipt_bytes_snapshot_baseline_and_cursor_roundtrip() {
    let bytes = b" [ {\"unknown\": true} ]\n".to_vec();
    let receipt = ResourceReceipt {
        request_key: "session/request".into(),
        scope: scope(),
        kind: K::Branches,
        endpoint: K::Branches.endpoint(&scope(), 1).unwrap(),
        status: 200,
        observed_at: "2026-12-05T00:00:00Z".into(),
        etag: Some("W/etag".into()),
        body: bytes.clone(),
    };
    let r: ResourceReceipt =
        serde_json::from_slice(&serde_json::to_vec(&receipt).unwrap()).unwrap();
    assert_eq!(r.body, bytes);
    let s = ResourceSnapshot {
        token: "session/unique-token".into(),
        scope: scope(),
        kind: K::Branches,
        observed_at: r.observed_at,
        records: parse(K::Branches, &fixture(K::Branches)).unwrap(),
        baseline: true,
    };
    let s: ResourceSnapshot = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
    assert!(s.baseline);
    let c = ResourceCommit {
        observations: vec![observation(K::Branches)],
        replayed: true,
    };
    let c: ResourceCommit = serde_json::from_value(serde_json::to_value(c).unwrap()).unwrap();
    assert!(c.replayed);
    let cursor = MixedHistoryCursor {
        sort_at: "2026-12-05T00:00:00Z".into(),
        stable_key: "worker-owned-stable-key".into(),
    };
    assert_eq!(
        serde_json::from_value::<MixedHistoryCursor>(serde_json::to_value(&cursor).unwrap())
            .unwrap(),
        cursor
    );
}

#[test]
fn resource_requests_are_bound_to_id_not_display_name() {
    for k in K::ALL {
        let original = k.endpoint(&scope(), 1).unwrap();
        let mut renamed = scope();
        renamed.repository_name = "another-owner/reused-name".into();
        assert_eq!(original, k.endpoint(&renamed, 1).unwrap());
        renamed.repository_name = "a/b?redirect=elsewhere".into();
        assert!(k.endpoint(&renamed, 1).is_err());
    }
}

#[test]
fn milestone_versions_ignore_counters_and_unknowns_but_track_metadata() {
    for k in [K::Issues, K::PullRequests] {
        let mut v = one(k);
        v["milestone"] = json!({"id": 9, "title": "Next", "state": "open"});
        let before = parse_one(k, v.clone()).unwrap().remove(0);
        v["milestone"]["open_issues"] = json!(42);
        v["milestone"]["closed_issues"] = json!(12);
        v["milestone"]["updated_at"] = json!("2026-12-05T00:00:00Z");
        v["milestone"]["future"] = json!({"nested": [1, 2]});
        let noisy = parse_one(k, v.clone()).unwrap().remove(0);
        assert_eq!(before.version, noisy.version);
        assert_eq!(noisy.raw, v);
        for (field, value) in [
            ("id", json!(10)),
            ("title", json!("Later")),
            ("state", json!("closed")),
        ] {
            let mut changed = v.clone();
            changed["milestone"][field] = value;
            assert_ne!(before.version, parse_one(k, changed).unwrap()[0].version);
        }
    }
}

#[test]
fn asset_versions_use_sorted_content_metadata_not_downloads_or_timestamps() {
    let mut v = one(K::Releases);
    v["assets"] = json!([
        {"id": 2, "name": "two.zip", "label": null, "size": 200, "state": "uploaded", "content_type": "application/zip", "browser_download_url": "https://example.test/two.zip"},
        {"id": 1, "name": "one.zip", "size": 100}
    ]);
    let before = parse_one(K::Releases, v.clone()).unwrap().remove(0);
    v["assets"][0]["download_count"] = json!(100);
    v["assets"][0]["updated_at"] = json!("2026-12-05T00:00:00Z");
    v["assets"][0]["future"] = json!({"count": 99});
    v["assets"].as_array_mut().unwrap().reverse();
    let noisy = parse_one(K::Releases, v.clone()).unwrap().remove(0);
    assert_eq!(before.version, noisy.version);
    assert_eq!(noisy.raw, v);
    for (field, value) in [
        ("id", json!(3)),
        ("name", json!("new.zip")),
        ("label", json!("New")),
        ("size", json!(201)),
        ("state", json!("new")),
        ("content_type", json!("application/octet-stream")),
        (
            "browser_download_url",
            json!("https://example.test/new.zip"),
        ),
    ] {
        let mut changed = v.clone();
        changed["assets"][1][field] = value;
        assert_ne!(
            before.version,
            parse_one(K::Releases, changed).unwrap()[0].version,
            "{field}"
        );
    }
}

#[test]
fn requested_reviewers_and_teams_track_only_sorted_ids_at_same_timestamp() {
    for field in ["requested_reviewers", "requested_teams"] {
        let mut v = one(K::PullRequests);
        v[field] = json!([{"id": 2, "login": "second"}, {"id": 1, "name": "first"}]);
        let before = parse_one(K::PullRequests, v.clone()).unwrap().remove(0);
        v[field][0]["future"] = json!({"count": 7});
        v[field][0]["login"] = json!("renamed");
        v[field].as_array_mut().unwrap().reverse();
        let noisy = parse_one(K::PullRequests, v.clone()).unwrap().remove(0);
        assert_eq!(before.version, noisy.version);
        assert_eq!(noisy.raw, v);
        v[field][0]["id"] = json!(3);
        let changed = parse_one(K::PullRequests, v.clone()).unwrap().remove(0);
        assert_eq!(before.updated_at, changed.updated_at);
        assert_ne!(before.version, changed.version);
        let mut r = observation(K::PullRequests);
        r.raw = v;
        assert!(ActivityRecord::Resource(r).actor().is_none());
    }
}

#[test]
fn nested_projection_types_and_optional_absence_are_explicit() {
    for (k, field) in [
        (K::Issues, "milestone"),
        (K::PullRequests, "requested_reviewers"),
        (K::PullRequests, "requested_teams"),
        (K::Releases, "assets"),
        (K::Issues, "labels"),
        (K::Issues, "assignees"),
    ] {
        let mut v = one(k);
        v.as_object_mut().unwrap().remove(field);
        let absent = parse_one(k, v.clone()).unwrap().remove(0);
        v[field] = Value::Null;
        assert_eq!(absent.version, parse_one(k, v.clone()).unwrap()[0].version);
        for bad in [
            json!(42),
            json!("bad"),
            json!({}),
            json!({"id": null}),
            json!({"id": 0}),
            json!({"id": "1"}),
        ] {
            v[field] = if field == "milestone" {
                bad
            } else {
                json!([bad])
            };
            assert!(
                matches!(parse_one(k, v.clone()), Err(ResourceError::Field { .. })),
                "{field}"
            );
        }
        let minimal = json!({"id": 1});
        v[field] = if field == "milestone" {
            minimal
        } else {
            json!([minimal])
        };
        assert!(parse_one(k, v.clone()).is_ok());
    }
    for (k, field, nested, bad) in [
        (K::Issues, "milestone", "title", json!(42)),
        (K::Issues, "milestone", "state", json!([])),
        (K::Releases, "assets", "size", json!(-1)),
        (K::Releases, "assets", "size", json!("100")),
        (K::Releases, "assets", "name", json!(false)),
        (K::Releases, "assets", "label", json!([])),
        (K::Releases, "assets", "content_type", json!({})),
    ] {
        let mut v = one(k);
        let mut child = json!({"id": 1});
        child[nested] = bad;
        v[field] = if field == "milestone" {
            child
        } else {
            json!([child])
        };
        assert!(parse_one(k, v).is_err(), "{field}/{nested}");
    }
}

#[test]
fn sha_case_is_canonical_only_in_versions() {
    for (k, path) in [
        (K::Branches, "/commit/sha"),
        (K::PullRequests, "/head/sha"),
        (K::PullRequests, "/base/sha"),
        (K::WorkflowRuns, "/head_sha"),
        (K::ReviewComments, "/commit_id"),
        (K::Releases, "/target_commitish"),
    ] {
        for length in [40, 64] {
            let mut v = one(k);
            if k == K::Releases {
                v["target_commitish"] = Value::Null;
            }
            *v.pointer_mut(path).unwrap() = json!("ab".repeat(length / 2));
            let lower = parse_one(k, v.clone()).unwrap().remove(0);
            *v.pointer_mut(path).unwrap() = json!("AB".repeat(length / 2));
            let upper = parse_one(k, v.clone()).unwrap().remove(0);
            assert_eq!(lower.version, upper.version, "{k:?} {path}");
            assert_eq!(upper.raw, v);
        }
    }
}

#[test]
fn labels_and_assignees_ignore_nested_unknowns_and_order() {
    for field in ["labels", "assignees"] {
        let mut v = one(K::Issues);
        v[field] = json!([{"id": 2, "name": "two"}, {"id": 1, "name": "one"}]);
        let before = parse_one(K::Issues, v.clone()).unwrap().remove(0);
        v[field][0]["future"] = json!({"counter": 42});
        v[field].as_array_mut().unwrap().reverse();
        let noisy = parse_one(K::Issues, v.clone()).unwrap().remove(0);
        assert_eq!(before.version, noisy.version);
        assert_eq!(noisy.raw, v);
    }
}

#[test]
fn nested_optional_metadata_null_equals_missing_and_branch_names_keep_case() {
    for (k, field, names) in [
        (K::Issues, "milestone", vec!["title", "state"]),
        (
            K::Releases,
            "assets",
            vec![
                "name",
                "label",
                "state",
                "content_type",
                "browser_download_url",
                "size",
            ],
        ),
        (K::Issues, "labels", vec!["name", "color", "description"]),
    ] {
        let mut v = one(k);
        let child = json!({"id": 1});
        v[field] = if field == "milestone" {
            child
        } else {
            json!([child])
        };
        let before = parse_one(k, v.clone()).unwrap().remove(0);
        let child = if field == "milestone" {
            &mut v[field]
        } else {
            &mut v[field][0]
        };
        for name in names {
            child[name] = Value::Null;
        }
        assert_eq!(before.version, parse_one(k, v).unwrap()[0].version);
    }
    let mut v = one(K::Releases);
    v["target_commitish"] = json!("Main");
    let before = parse_one(K::Releases, v.clone()).unwrap().remove(0);
    v["target_commitish"] = json!("main");
    assert_ne!(
        before.version,
        parse_one(K::Releases, v).unwrap()[0].version
    );
}

#[test]
fn version_digest_matches_canonical_selected_json() {
    let mut v = one(K::Branches);
    v["commit"]["sha"] = json!("a".repeat(40));
    let record = parse_one(K::Branches, v).unwrap().remove(0);
    // SHA-256 of the selected canonical JSON array, not the whole native object.
    assert_eq!(
        record.version,
        "v1:sha256:9501b2e105d86031b808b660f2ea539aa9f29c108a8a5f1900f773a95b2db7c8"
    );
}

#[test]
fn huge_bodies_have_bounded_versions_and_same_timestamp_edits_change_digest() {
    for k in [
        K::PullRequests,
        K::Issues,
        K::IssueComments,
        K::ReviewComments,
        K::Releases,
    ] {
        let mut v = one(k);
        v["body"] = json!("large body 🦀\n".repeat(100_000));
        let before = parse_one(k, v.clone()).unwrap().remove(0);
        assert_eq!(before.version.len(), 74);
        assert_eq!(before.raw, v);
        v["body"] = json!(format!("{}edited", v["body"].as_str().unwrap()));
        let after = parse_one(k, v.clone()).unwrap().remove(0);
        assert_eq!(before.updated_at, after.updated_at);
        assert_eq!(after.version.len(), 74);
        assert_ne!(before.version, after.version);
        assert_eq!(after.raw, v);
    }
}
