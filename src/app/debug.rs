use iced::{
    Alignment, Color, Element, Length,
    widget::{button, column, container, row, scrollable, svg, text},
};

use super::{App, Clock, Message};

impl App {
    pub(super) fn debug_view(&self) -> Element<'_, Message> {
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

        let mut contents = column![
            text(if self.preferences.live_github {self.github.debug_summary(Clock::now())} else {"Offline mock mode; no network requests".into()}).size(12),
            text(format!("Collection: {} · minimum polling interval: {}",if self.preferences.activity_enabled {"enabled"} else {"paused"},self.preferences.poll_interval)).size(12),
            text(self.debug_geometry()).size(12),
            text(format!("Sound: {} · playing: {} · queued: {}",self.preferences.sounds.enabled,self.sound_playing,self.sound_queue.len())).size(12),
            text("Blocked repositories").size(15),
            text("451 means Unavailable For Legal Reasons, not the normal rate-limit response. Blocked repositories stay paused until Refresh.")
                .size(12),
        ]
        .spacing(10);
        let blocked = self.github.blocked_repositories();
        if blocked.is_empty() {
            contents = contents.push(text("None").size(12));
        }
        for (id, name, reason) in blocked {
            contents = contents.push(text(format!("{name} ({id}): {reason}")).size(12));
        }
        contents = contents.push(
            text(format!(
                "Pending unarchived batches: {}",
                self.unarchived.len()
            ))
            .size(12),
        );
        if let Some(warning) = &self.archive_warning {
            contents = contents.push(text(format!("Archive: {warning}")).size(12));
        }
        if let Some(warning) = &self.history_warning {
            contents = contents.push(text(format!("History: {warning}")).size(12));
        }
        if let Some(warning) = &self.sound_warning {
            contents = contents.push(text(format!("Sound: {warning}")).size(12));
        }
        contents = contents.push(text("Recent requests · newest first").size(15));
        if self.debug_log.is_empty() {
            contents = contents.push(text("No recent requests").size(12));
        }
        for entry in &self.debug_log {
            contents = contents.push(
                text(entry)
                    .size(12)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }

        container(
            column![header, scrollable(contents).height(Length::Fill)]
                .spacing(12)
                .height(Length::Fill),
        )
        .padding(12)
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
