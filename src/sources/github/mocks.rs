use super::{EventOrigin, Feed, FeedEvent, Repository};

pub struct MockDataset;

impl MockDataset {
    pub fn load() -> serde_json::Result<Feed> {
        let mut feed = Feed::default();
        let captured: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../fixtures/sources/github/captured/events.json"
        ))?;
        let events = captured
            .into_iter()
            .map(FeedEvent::from_value)
            .collect::<Result<Vec<_>, _>>()?;
        feed.ingest(events, EventOrigin::Captured);
        let mut events = Vec::new();
        for example in [
            include_str!("../../../fixtures/sources/github/events/push.json"),
            include_str!("../../../fixtures/sources/github/events/pull-request.json"),
            include_str!("../../../fixtures/sources/github/events/issue-comment.json"),
            include_str!("../../../fixtures/sources/github/events/review.json"),
            include_str!("../../../fixtures/sources/github/events/review-comment.json"),
        ] {
            events.push(FeedEvent::from_value(serde_json::from_str(example)?)?);
        }
        feed.ingest(events, EventOrigin::Synthetic);
        let mut repositories: Vec<Repository> = serde_json::from_str(include_str!(
            "../../../fixtures/sources/github/captured/repositories.json"
        ))?;
        for item in &feed.events {
            repositories.push(Repository {
                id: item.event.repository_id(),
                full_name: item.event.repository_name().to_owned(),
            });
        }
        feed.set_repositories(repositories);
        Ok(feed)
    }
}
