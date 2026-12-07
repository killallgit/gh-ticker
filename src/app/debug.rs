use iced::{
    Alignment, Color, Element, Length,
    widget::{button, column, container, row, scrollable, svg, text},
};

use std::time::{Duration, Instant};

use super::{App, Clock, Message, Request};

#[derive(Default)]
pub(super) struct RequestCounts {
    polling: u64,
    discovery: u64,
    last_polling_dispatch: Option<Instant>,
}

impl RequestCounts {
    // Count at the transport dispatch boundary, never from ticks, replies or log lines.
    pub(super) fn record(&mut self, request: &Request, now: Instant) {
        if request.is_collection() {
            self.polling = self.polling.saturating_add(1);
            self.last_polling_dispatch = Some(now);
        } else {
            self.discovery = self.discovery.saturating_add(1);
        }
    }

    pub(super) fn polling_activity(&self, now: Instant) -> (String, bool) {
        let Some(dispatched_at) = self.last_polling_dispatch else {
            return ("Polling · no dispatches this session".into(), false);
        };
        let elapsed = now.saturating_duration_since(dispatched_at);
        (
            format!(
                "Latest polling dispatch #{} · {}s ago",
                self.polling,
                elapsed.as_secs()
            ),
            elapsed < Duration::from_millis(500),
        )
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "Requests dispatched this session · polling: {} · account / discovery: {}",
            self.polling, self.discovery
        )
    }
}

fn detail(value: impl Into<String>) -> Element<'static, Message> {
    text(value.into())
        .size(12)
        .width(Length::Fill)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

// Keep request wrapping and the idle/active transition from moving everything below it.
fn inflight(value: &str) -> Element<'_, Message> {
    container(
        column![
            text("In-flight request").size(12),
            scrollable(detail(value)).height(Length::Fill),
        ]
        .spacing(4),
    )
    .height(64)
    .width(Length::Fill)
    .into()
}

fn polling_activity(counts: &RequestCounts, now: Instant) -> Element<'static, Message> {
    let (label, recent) = counts.polling_activity(now);
    container(
        text(label)
            .size(12)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
            .color(if recent {
                Color::from_rgb8(126, 192, 255)
            } else {
                Color::from_rgb8(173, 191, 210)
            }),
    )
    .center_y(32)
    .width(Length::Fill)
    .into()
}

impl App {
    fn collection_status(&self) -> &'static str {
        if !self.preferences.live_github {
            "Offline mock · no network requests"
        } else if !self.preferences.activity_enabled {
            "Collection paused"
        } else if self.refresh_due.is_some() {
            "Refresh pending"
        } else if self.archive_required && self.event_archive.is_none() {
            "Collection waiting for archive storage"
        } else if !self.unarchived.is_empty()
            || !self.resource_receipts.is_empty()
            || !self.pending_replies.is_empty()
            || !self.pending_resources.is_empty()
        {
            "Collection waiting for archive writes"
        } else {
            "Collection enabled"
        }
    }

    pub(super) fn debug_view(&self) -> Element<'_, Message> {
        let now = Clock::now();
        let header = row![
            text("Debug").size(18).width(Length::Fill),
            button("Clear log")
                .on_press(Message::ClearDebug)
                .style(button::text),
            button(
                svg(svg::Handle::from_memory(
                    include_bytes!("../../assets/close.svg").as_slice()
                ))
                .width(14)
                .height(14)
            )
            .padding(6)
            .on_press(Message::CloseDebug)
            .style(button::text),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut status = column![detail(self.collection_status())].spacing(4);
        if self.preferences.live_github {
            status = status.push(detail(self.github.status()));
        }
        status = status.push(detail(self.request_counts.summary()));
        let current = if self.preferences.live_github {
            self.github
                .inflight_endpoint()
                .unwrap_or("Idle · no request in flight")
        } else {
            "Idle · offline mock mode"
        };

        let mut contents = column![text("Status & timing").size(15)].spacing(8);
        if self.preferences.live_github {
            if let Some(problem) = self.github.problem() {
                contents = contents.push(detail(format!("GitHub: {problem}")));
            }
            if let Some(wait) = self.github.waiting_status(
                &self.preferences.github,
                self.preferences.poll_interval,
                now,
            ) {
                contents = contents.push(detail(wait));
            }
            contents = contents.push(detail(format!(
                "Minimum polling interval: {} · requests run one at a time",
                self.preferences.poll_interval
            )));
            for line in self.github.polling_diagnostics(now) {
                contents = contents.push(detail(line));
            }
        }
        contents = contents.push(detail(format!(
            "Archive backlog · event batches: {} · resource receipts: {} · replies: {} · snapshots: {}",
            self.unarchived.len(), self.resource_receipts.len(), self.pending_replies.len(), self.pending_resources.len()
        )));
        contents = contents.push(detail(format!(
            "Sound: {} · {} · queued: {}",
            if self.preferences.sounds.enabled {
                "enabled"
            } else {
                "off"
            },
            if self.sound_playing {
                "playing"
            } else {
                "idle"
            },
            self.sound_queue.len()
        )));
        for (label, warning) in [
            ("Archive", &self.archive_warning),
            ("History", &self.history_warning),
            ("Sound", &self.sound_warning),
        ] {
            if let Some(warning) = warning {
                contents = contents.push(detail(format!("{label}: {warning}")));
            }
        }

        let blocked = self.github.blocked_repositories();
        contents =
            contents.push(text(format!("Blocked repositories · {}", blocked.len())).size(15));
        if blocked.is_empty() {
            contents = contents.push(detail("No repositories suspended by HTTP 451. This does not mean all repositories are being polled; watch settings, permissions and rate limits still apply."));
        } else {
            contents = contents.push(detail("Polling suspended for these repositories: GitHub returned HTTP 451 (Unavailable For Legal Reasons). This is not a rate limit and will not clear when the budget resets. Other eligible repositories can continue."));
            contents = contents.push(
                button("Refresh to retry blocked repositories")
                    .on_press(Message::RefreshGithub)
                    .style(button::secondary),
            );
            contents = contents.push(detail("Refresh retries discovery and clears these suspensions; it cannot bypass GitHub restrictions or rate limits."));
            for (id, name, reason) in blocked {
                contents = contents.push(detail(format!("{name} · repository ID {id}\n{reason}")));
            }
        }

        contents = contents
            .push(text("Window geometry").size(15))
            .push(detail(self.debug_geometry()))
            .push(text("Build identity").size(15))
            .push(detail(gh_ticker::build_identity::description()))
            .push(text(format!("Recent request log · {} / 100 records · newest first", self.debug_log.len())).size(15))
            .push(detail("Metadata only. Request totals above survive Clear log and Refresh; they reset when the app restarts. Dispatched requests are not the same as charged GitHub quota."));
        if self.debug_log.is_empty() {
            contents = contents.push(detail("No request records yet, or the log was cleared."));
        }
        for entry in &self.debug_log {
            contents = contents.push(detail(entry.clone()));
        }

        container(
            column![
                header,
                status,
                polling_activity(&self.request_counts, now.monotonic),
                inflight(current),
                scrollable(contents).height(Length::Fill)
            ]
            .spacing(10)
            .height(Length::Fill),
        )
        .padding(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Color::from_rgb8(17, 25, 35).into()),
            text_color: Some(Color::from_rgb8(231, 237, 245)),
            ..Default::default()
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{
        Size,
        advanced::{layout, widget::Tree},
    };

    #[test]
    fn build_identity_wraps_within_minimum_debug_width() {
        let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
        for width in [504.0, 744.0] {
            let mut element = detail(gh_ticker::build_identity::description());
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY)),
            );
            assert_eq!(node.size().width, width);
            assert!(node.size().height.is_finite());
            assert!(node.size().height > 0.0);
            assert!(node.size().height < 300.0);
        }
    }

    #[test]
    fn polling_indicator_has_a_brief_highlight_and_retains_dispatch_identity() {
        let now = Instant::now();
        let mut counts = RequestCounts::default();
        assert_eq!(
            counts.polling_activity(now),
            ("Polling · no dispatches this session".into(), false)
        );
        counts.polling = 1;
        counts.last_polling_dispatch = Some(now);
        assert_eq!(
            counts.polling_activity(now + Duration::from_millis(499)),
            ("Latest polling dispatch #1 · 0s ago".into(), true)
        );
        assert_eq!(
            counts.polling_activity(now + Duration::from_millis(500)),
            ("Latest polling dispatch #1 · 0s ago".into(), false)
        );
        assert_eq!(
            counts.polling_activity(now + Duration::from_secs(8)),
            ("Latest polling dispatch #1 · 8s ago".into(), false)
        );
        counts.polling = 2;
        counts.last_polling_dispatch = Some(now + Duration::from_secs(9));
        assert_eq!(
            counts.polling_activity(now + Duration::from_secs(9)),
            ("Latest polling dispatch #2 · 0s ago".into(), true)
        );
    }

    #[test]
    fn polling_indicator_height_is_stable_before_during_and_after_dispatch() {
        let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
        let now = Instant::now();
        for width in [504.0, 744.0] {
            for counts in [
                RequestCounts::default(),
                RequestCounts {
                    polling: 1,
                    last_polling_dispatch: Some(now),
                    ..Default::default()
                },
                RequestCounts {
                    polling: u64::MAX,
                    last_polling_dispatch: Some(now - Duration::from_secs(86_400)),
                    ..Default::default()
                },
            ] {
                let mut element = polling_activity(&counts, now);
                let mut tree = Tree::new(&element);
                let node = element.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, Size::new(width, 300.0)),
                );
                assert_eq!(node.size(), Size::new(width, 32.0));
            }
        }
    }

    #[test]
    fn inflight_height_is_stable_for_idle_and_long_requests() {
        let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
        for width in [504.0, 744.0] {
            for value in [
                "Idle · no request in flight".to_owned(),
                "/repositories/123/pulls/comments?per_page=100&page=1&sort=updated&direction=desc"
                    .repeat(8),
            ] {
                let mut element = inflight(&value);
                let mut tree = Tree::new(&element);
                let node = element.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, Size::new(width, 300.0)),
                );
                assert_eq!(node.size(), Size::new(width, 64.0));
            }
        }
    }
}
