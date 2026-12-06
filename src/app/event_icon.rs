use iced::widget::svg::Handle;

pub(super) fn handle(kind: &str, action: Option<&str>) -> Handle {
    let bytes: &'static [u8] = match kind {
        "PullRequestEvent" if action == Some("synchronize") => {
            include_bytes!("../../assets/events/push.svg")
        }
        "PullRequestEvent" | "PullRequestObservation" => {
            include_bytes!("../../assets/events/pull-request.svg")
        }
        "PullRequestReviewEvent" => include_bytes!("../../assets/events/review.svg"),
        "IssueCommentEvent"
        | "PullRequestReviewCommentEvent"
        | "CommitCommentEvent"
        | "IssueCommentObservation"
        | "ReviewCommentObservation" => {
            include_bytes!("../../assets/events/comment.svg")
        }
        "IssuesEvent" | "IssueObservation" => include_bytes!("../../assets/events/issue.svg"),
        "PushEvent" | "BranchObservation" => include_bytes!("../../assets/events/push.svg"),
        "CreateEvent" => include_bytes!("../../assets/events/create.svg"),
        "DeleteEvent" => include_bytes!("../../assets/events/delete.svg"),
        "ReleaseEvent" | "ReleaseObservation" => include_bytes!("../../assets/events/release.svg"),
        "WatchEvent" => include_bytes!("../../assets/events/star.svg"),
        "ForkEvent" => include_bytes!("../../assets/events/fork.svg"),
        "GollumEvent" => include_bytes!("../../assets/events/wiki.svg"),
        "DiscussionEvent" => include_bytes!("../../assets/events/discussion.svg"),
        "MemberEvent" => include_bytes!("../../assets/events/member.svg"),
        "WorkflowRunObservation" => include_bytes!("../../assets/events/activity.svg"),
        "PublicEvent" => include_bytes!("../../assets/events/public.svg"),
        _ => include_bytes!("../../assets/events/activity.svg"),
    };
    Handle::from_memory(bytes)
}

pub(super) fn slug(kind: &str, action: Option<&str>) -> String {
    match action {
        Some(action) => format!("{kind} - {action}"),
        None => kind.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_with_action_preserves_source_text() {
        assert_eq!(
            slug("PullRequestReviewEvent", Some("created")),
            "PullRequestReviewEvent - created"
        );
        assert_eq!(
            slug(" CustomKind ", Some(" Action ")),
            " CustomKind  -  Action "
        );
        assert_eq!(slug("CustomKind", Some("")), "CustomKind - ");
    }

    #[test]
    fn slug_without_action_is_exact_kind() {
        assert_eq!(
            slug("PullRequestReviewEvent", None),
            "PullRequestReviewEvent"
        );
        assert_eq!(slug(" CustomKind ", None), " CustomKind ");
    }

    #[test]
    fn known_kinds_have_nonfallback_icons() {
        let fallback = handle("UnknownEvent", None);
        for kind in [
            "CommitCommentEvent",
            "CreateEvent",
            "DeleteEvent",
            "DiscussionEvent",
            "ForkEvent",
            "GollumEvent",
            "IssueCommentEvent",
            "IssuesEvent",
            "MemberEvent",
            "PublicEvent",
            "PullRequestEvent",
            "PullRequestReviewEvent",
            "PullRequestReviewCommentEvent",
            "PushEvent",
            "ReleaseEvent",
            "WatchEvent",
        ] {
            assert_ne!(handle(kind, None), fallback, "{kind}");
        }
    }

    #[test]
    fn observations_reuse_icons_without_claiming_event_kinds() {
        for (observed, canonical) in [
            ("BranchObservation", "PushEvent"),
            ("PullRequestObservation", "PullRequestEvent"),
            ("IssueObservation", "IssuesEvent"),
            ("IssueCommentObservation", "IssueCommentEvent"),
            ("ReviewCommentObservation", "PullRequestReviewCommentEvent"),
            ("ReleaseObservation", "ReleaseEvent"),
        ] {
            assert_eq!(handle(observed, Some("observed")), handle(canonical, None));
            assert_eq!(
                slug(observed, Some("observed")),
                format!("{observed} - observed")
            );
        }
    }

    #[test]
    fn comment_kinds_share_an_icon() {
        assert_eq!(
            handle("IssueCommentEvent", None),
            handle("PullRequestReviewCommentEvent", None)
        );
        assert_eq!(
            handle("IssueCommentEvent", None),
            handle("CommitCommentEvent", None)
        );
    }

    #[test]
    fn synchronize_uses_push_icon_but_opened_keeps_pull_request_icon() {
        assert_eq!(
            handle("PullRequestEvent", Some("synchronize")),
            handle("PushEvent", None)
        );
        assert_eq!(
            handle("PullRequestEvent", Some("opened")),
            handle("PullRequestEvent", None)
        );
        assert_ne!(
            handle("PullRequestEvent", Some("opened")),
            handle("PushEvent", None)
        );
    }
}
