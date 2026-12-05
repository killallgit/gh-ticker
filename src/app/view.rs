use gh_ticker::sound::{SoundMode, SoundTarget};
use gh_ticker::sources::github::{
    Repository,
    owners::{OwnerGroup, group_repositories},
};
use iced::{
    Alignment, Color, Element, Length, Point, mouse,
    widget::{
        button, checkbox, column, container, mouse_area, pick_list, row, rule::horizontal,
        scrollable, sensor, svg, text, text_input, toggler, tooltip,
    },
};
use std::collections::BTreeMap;

use super::{
    App, BAR_HEIGHT, FEED_SCROLL_ID, HISTORY_PAGE_SIZE, Message, Page, SubscriptionTab, arrival,
    event_icon,
};
use gh_ticker::sources::github::drilldown::{Grouping, groups};
use gh_ticker::window_layout::{ContentPart, FOOTER_HEIGHT, Surface};

const INK: Color = Color::from_rgb8(231, 237, 245);
const MUTED: Color = Color::from_rgb8(164, 180, 200);
const BLUE: Color = Color::from_rgb8(130, 184, 248);
const HEADER: Color = Color::from_rgb8(27, 43, 64);
const GRIP_SIZE: f32 = 14.0;
const FOOTER_INSET: f32 = 8.0;

const GROUND: Color = Color::from_rgb8(17, 25, 35);
const ERROR: Color = Color::from_rgb8(255, 170, 160);
const COUNT_WIDTH: f32 = 40.0;

fn compact_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl Into<iced::widget::Text<'a>>,
    position: tooltip::Position,
) -> iced::widget::Tooltip<'a, Message> {
    tooltip(content, label.into().size(11), position).padding(8)
}

impl App {
    pub fn view(&self, id: iced::window::Id) -> Element<'_, Message> {
        if self.debug_window == Some(id) {
            self.debug_view()
        } else if self.controls_window == Some(id) {
            self.controls_view()
        } else if self.window == Some(id) {
            self.ticker_view()
        } else {
            container(text("")).into()
        }
    }

    fn ticker_view(&self) -> Element<'_, Message> {
        let collapsed = self.preferences.collapsed;
        let content = if collapsed {
            column![self.status_footer(true)]
        } else {
            let drag = mouse_area(container(text("")).width(Length::Fill).height(BAR_HEIGHT))
                .on_press(Message::Drag)
                .interaction(mouse::Interaction::Grab);
            let drag_bar = container(
                row![
                    drag,
                    compact_tooltip(
                        button(text("-").size(16))
                            .padding([2, 10])
                            .on_press(Message::ToggleCollapsed)
                            .style(button::text),
                        "Collapse",
                        tooltip::Position::Bottom
                    )
                ]
                .align_y(Alignment::Center),
            )
            .height(BAR_HEIGHT)
            .style(|_| container::Style {
                background: Some(HEADER.into()),
                ..Default::default()
            });
            column![drag_bar, self.activity_feed(), self.status_footer(false)]
        };
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(GROUND.into()),
                text_color: Some(INK),
                ..Default::default()
            })
            .into()
    }

    fn status_footer(&self, collapsed: bool) -> Element<'_, Message> {
        let height = if collapsed { BAR_HEIGHT } else { FOOTER_HEIGHT };
        let now = super::Clock::now();
        let label = self.footer_label(now);
        let status: Element<'_, Message> = if collapsed {
            let title = container(
                text(label)
                    .size(10)
                    .color(MUTED)
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true);
            let mut summary = row![title].spacing(8).align_y(Alignment::Center);
            if let Some(waiting) = self.collection_wait_status(now) {
                summary = summary.push(
                    text(waiting)
                        .size(10)
                        .color(MUTED)
                        .wrapping(text::Wrapping::None),
                );
            }
            mouse_area(
                container(summary)
                    .width(Length::Fill)
                    .height(height - 1.0)
                    .align_y(Alignment::Center),
            )
            .on_press(Message::Drag)
            .interaction(mouse::Interaction::Grab)
            .into()
        } else {
            text(label).size(10).color(MUTED).width(Length::Fill).into()
        };
        let mut controls = row![].spacing(5).align_y(Alignment::Center);
        controls = controls.push(status);
        if self.warning.is_some()
            || self.save_warning.is_some()
            || self.archive_warning.is_some()
            || self.history_warning.is_some()
            || (self.preferences.live_github && self.github.problem().is_some())
        {
            controls = controls.push(
                button(text("Error").size(10).color(ERROR))
                    .padding([2, 4])
                    .on_press(Message::Debug)
                    .style(button::text),
            );
        }
        if collapsed {
            controls = controls.push(compact_tooltip(
                button(text("+").size(15))
                    .padding([2, 8])
                    .on_press(Message::ToggleCollapsed)
                    .style(button::text),
                "Expand",
                tooltip::Position::Top,
            ));
        } else {
            controls = controls.push(compact_tooltip(
                button(text("Fit").size(10))
                    .padding([4, 7])
                    .on_press(Message::FitContent)
                    .style(button::text),
                "Fit height to content",
                tooltip::Position::Top,
            ));
        }
        controls = controls.push(compact_tooltip(
            button(
                svg(svg::Handle::from_memory(
                    include_bytes!("../../assets/settings.svg").as_slice(),
                ))
                .width(14)
                .height(14),
            )
            .padding(6)
            .on_press(Message::Settings)
            .style(button::text),
            "Settings",
            tooltip::Position::Top,
        ));
        if !collapsed {
            let origin = Point::new(
                self.actual_size.width - FOOTER_INSET - GRIP_SIZE,
                self.actual_size.height - (FOOTER_HEIGHT - 1.0 + GRIP_SIZE) / 2.0,
            );
            controls = controls.push(compact_tooltip(
                mouse_area(
                    svg(svg::Handle::from_memory(
                        include_bytes!("../../assets/resize.svg").as_slice(),
                    ))
                    .width(GRIP_SIZE)
                    .height(GRIP_SIZE),
                )
                .on_move(move |point| {
                    Message::GripPointer(Point::new(origin.x + point.x, origin.y + point.y))
                })
                .on_press(Message::ResizeBegin)
                .interaction(mouse::Interaction::ResizingDiagonallyDown),
                "Resize window",
                tooltip::Position::Top,
            ));
        }
        column![
            horizontal(1),
            container(controls)
                .height(height - 1.0)
                .padding([0.0, FOOTER_INSET])
                .align_y(Alignment::Center)
                .style(|_| container::Style {
                    background: Some(HEADER.into()),
                    ..Default::default()
                })
        ]
        .height(height)
        .into()
    }

    fn activity_feed(&self) -> Element<'_, Message> {
        let matches = self.visible_events();
        let now = chrono::Local::now();
        let mut search = row![
            compact_tooltip(
                button(
                    svg(svg::Handle::from_memory(
                        include_bytes!("../../assets/filter.svg").as_slice()
                    ))
                    .width(16)
                    .height(16)
                )
                .padding(6)
                .style(button::text)
                .on_press(Message::Subscriptions),
                "Subscriptions",
                tooltip::Position::Bottom,
            ),
            text_input("Filter title, repo, person, or type…", &self.query)
                .on_input(Message::Filter)
                .style(search_style)
                .size(12)
                .padding([10, 12]),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if !self.query.is_empty() {
            search = search.push(
                button(text("Clear").size(12))
                    .on_press(Message::Filter(String::new()))
                    .style(button::text),
            );
        }
        let mut entries = column![].spacing(0);
        for item in matches.iter().filter(|_| self.grouping == Grouping::All) {
            let event = &item.event;
            let entry = row![
                compact_tooltip(
                    container(
                        svg(event_icon::handle(event.kind(), event.action()))
                            .width(16)
                            .height(16)
                    )
                    .padding([1, 0]),
                    text(event_icon::slug(event.kind(), event.action())),
                    tooltip::Position::Top,
                ),
                column![
                    text(event.title()).size(13),
                    text(event.repository_name()).size(10).color(MUTED),
                ]
                .spacing(4)
                .width(Length::Fill),
                compact_tooltip(
                    text(gh_ticker::event_time::label(event.created_at(), &now))
                        .size(11)
                        .color(MUTED),
                    text(format!("{} · {}", item.origin.label(), event.created_at())),
                    tooltip::Position::Top,
                ),
            ]
            .spacing(10);
            let entry: Element<'_, Message> = column![
                container(entry).padding([8, 12]).width(Length::Fill),
                horizontal(1)
            ]
            .into();
            let entry = match self.arrivals.get(event.id()) {
                Some(start) => arrival::reveal(
                    entry,
                    start.elapsed().as_secs_f32() / arrival::DURATION.as_secs_f32(),
                ),
                None => entry,
            };
            entries = entries.push(entry);
        }
        if self.grouping != Grouping::All {
            for group in groups(&matches, self.grouping) {
                let contents = column![
                    row![
                        text(group.label).size(13).width(Length::Fill),
                        text(format!("{} events", group.count)).size(12).color(BLUE)
                    ]
                    .spacing(10),
                    text(format!(
                        "Latest {}",
                        gh_ticker::event_time::label(&group.latest_at, &now)
                    ))
                    .size(11)
                    .color(MUTED),
                ]
                .spacing(5);
                entries = entries
                    .push(
                        button(contents)
                            .width(Length::Fill)
                            .padding([8, 12])
                            .style(button::text)
                            .on_press(Message::DrillInto(group.key)),
                    )
                    .push(horizontal(1));
            }
        }
        let body: Element<'_, Message> = if matches.is_empty() {
            let has_view = !self.query.is_empty() || self.drill.is_active();
            let (label, action) = if !self.preferences.activity_enabled {
                ("Resume", Message::ActivityEnabled(true))
            } else if has_view {
                ("Reset view", Message::ResetView)
            } else {
                ("Reset filters", Message::ResetFilters)
            };
            container(
                column![
                    text(if self.preferences.activity_enabled {
                        "No activity to show"
                    } else {
                        "Paused"
                    })
                    .size(13)
                    .color(MUTED),
                    button(text(label).size(11))
                        .padding([3, 7])
                        .style(button::text)
                        .on_press(action)
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .padding(10)
            .center_x(Length::Fill)
            .into()
        } else {
            entries.into()
        };
        let mut toolbar = column![
            container(search).padding(iced::Padding {
                bottom: 6.0,
                ..Default::default()
            }),
            self.grouping_tabs(),
            self.view_facets(),
        ]
        .spacing(6);
        if let Some(history) = &self.history {
            toolbar = toolbar.push(compact_tooltip(
                row![
                    text(format!(
                        "Page {} · {HISTORY_PAGE_SIZE}/page",
                        history.previous.len() + 1
                    ))
                    .size(10)
                    .color(MUTED)
                    .width(Length::Fill),
                    button(text("Newer").size(11))
                        .padding([4, 7])
                        .style(button::secondary)
                        .on_press_maybe(
                            (!history.previous.is_empty()).then_some(Message::NewerEvents)
                        ),
                    button(text("Older").size(11))
                        .padding([4, 7])
                        .style(button::secondary)
                        .on_press_maybe(history.next.as_ref().map(|_| Message::OlderEvents)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                "Search, filters and group counts apply to this page",
                tooltip::Position::Bottom,
            ));
        }
        let feed_toolbar = container(toolbar).padding([6, 10]);
        // Measure the natural empty-state height, not the full centered viewport, for Fit.
        let body = measured(body, Surface::Stream, ContentPart::Body);
        let content: Element<'_, Message> = if matches.is_empty() {
            container(body)
                .width(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else {
            scrollable(arrival::natural_height(body))
                .id(FEED_SCROLL_ID)
                .spacing(0)
                .height(Length::Fill)
                .into()
        };
        column![
            measured(feed_toolbar, Surface::Stream, ContentPart::Toolbar),
            content,
        ]
        .height(Length::Fill)
        .into()
    }

    fn grouping_tabs(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6);
        for (grouping, label) in [
            (Grouping::All, "All events"),
            (Grouping::Repositories, "By repo"),
            (Grouping::EventTypes, "By type"),
            (Grouping::People, "By person"),
        ] {
            tabs = tabs.push(
                button(text(label).size(12))
                    .padding([6, 9])
                    .on_press(Message::GroupBy(grouping))
                    .style(move |_, status| tab_style(grouping == self.grouping, status)),
            );
        }
        container(tabs).align_right(Length::Fill).into()
    }

    fn view_facets(&self) -> Element<'_, Message> {
        let mut controls = column![].spacing(2);
        let mut active = Vec::new();
        if let Some(id) = self.drill.repository {
            let name = self
                .data
                .repositories
                .iter()
                .find(|repo| repo.id == id)
                .map(|repo| repo.full_name.clone())
                .unwrap_or_else(|| id.to_string());
            active.push((Grouping::Repositories, format!("Repo: {name}")));
        }
        if let Some(kind) = &self.drill.kind {
            active.push((Grouping::EventTypes, format!("Type: {kind}")));
        }
        if let Some(id) = self.drill.actor {
            let name = self
                .data
                .actors()
                .into_iter()
                .find(|actor| actor.id == id)
                .map(|actor| actor.login)
                .unwrap_or_else(|| id.to_string());
            active.push((Grouping::People, format!("Person: {name}")));
        }
        for (grouping, label) in active {
            controls = controls.push(
                row![
                    text(label).size(12).color(MUTED).width(Length::Fill),
                    button(text("Clear").size(11))
                        .style(button::text)
                        .on_press(Message::ClearDrill(grouping))
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            );
        }
        if self.drill.is_active() {
            controls = controls.push(
                button(text("Reset drill-down").size(11))
                    .style(button::text)
                    .on_press(Message::ResetDrill),
            );
        }
        controls.into()
    }

    fn controls_view(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6).align_y(Alignment::Center);
        for (page, label, message) in [
            (Page::Subscriptions, "Filters", Message::Subscriptions),
            (Page::Settings, "Settings", Message::Settings),
        ] {
            tabs = tabs.push(
                button(text(label).size(12))
                    .padding([6, 9])
                    .on_press(message)
                    .style(move |_, status| tab_style(self.page == page, status)),
            );
        }
        let header = row![
            container(tabs).width(Length::Fill),
            compact_tooltip(
                button(
                    svg(svg::Handle::from_memory(
                        include_bytes!("../../assets/close.svg").as_slice()
                    ))
                    .width(14)
                    .height(14)
                )
                .padding(6)
                .style(button::text)
                .on_press(Message::Back),
                "Close controls",
                tooltip::Position::Bottom,
            ),
        ]
        .align_y(Alignment::Center);
        let body = match self.page {
            Page::Subscriptions => self.subscriptions_page(),
            Page::Settings => self.application_settings(),
            Page::Activity => container(text("")).into(),
        };
        container(
            column![
                measured(
                    container(header).padding([8, 10]),
                    self.surface(),
                    ContentPart::SettingsHeader,
                ),
                body,
            ]
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(GROUND.into()),
            text_color: Some(INK),
            ..Default::default()
        })
        .into()
    }

    fn subscriptions_page(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6);
        for (tab, label) in [
            (SubscriptionTab::Repositories, "Repos"),
            (SubscriptionTab::Types, "Event types"),
            (SubscriptionTab::People, "People"),
        ] {
            tabs = tabs.push(
                button(text(label).size(12))
                    .padding([6, 9])
                    .on_press(Message::OpenTab(tab))
                    .style(move |_, status| tab_style(self.subscription_tab == tab, status)),
            );
        }
        column![
            container(tabs).align_right(Length::Fill).padding([8, 10]),
            self.subscription_filters(),
        ]
        .height(Length::Fill)
        .into()
    }

    fn subscription_filters(&self) -> Element<'_, Message> {
        let query = self.subscription_query.trim().to_lowercase();
        let placeholder = match self.subscription_tab {
            SubscriptionTab::Repositories => "Search repositories…",
            SubscriptionTab::Types => "Search event types…",
            SubscriptionTab::People => "Search seen actors…",
        };
        let mut choices = column![].spacing(0);
        let kinds = self.data.event_types();
        let mut counts: BTreeMap<u64, BTreeMap<&str, usize>> = BTreeMap::new();
        for item in &self.data.events {
            *counts
                .entry(item.event.repository_id())
                .or_default()
                .entry(item.event.kind())
                .or_default() += 1;
        }
        let mut matching = 0;
        let mut enabled = 0;
        match self.subscription_tab {
            SubscriptionTab::Repositories => {
                for owner in group_repositories(&self.data.repositories, &query) {
                    matching += owner.matching.len();
                    enabled += owner
                        .matching
                        .iter()
                        .filter(|repo| {
                            self.preferences
                                .github
                                .repository_allowed(repo.id, &repo.full_name)
                        })
                        .count();
                    choices = choices.push(self.owner_tree_row(owner, &kinds, &counts));
                }
            }
            SubscriptionTab::Types => {
                for kind in self.data.event_types() {
                    if !kind.to_lowercase().contains(&query) {
                        continue;
                    }
                    matching += 1;
                    let selected = self.preferences.github.kind_enabled(&kind);
                    enabled += usize::from(selected);
                    let count = self
                        .data
                        .events
                        .iter()
                        .filter(|item| item.event.kind() == kind)
                        .count();
                    choices =
                        choices.push(selection_row(kind.clone(), count, selected, move |value| {
                            Message::EventType(kind.clone(), value)
                        }));
                }
            }
            SubscriptionTab::People => {
                for actor in self.data.actors() {
                    if !actor.login.to_lowercase().contains(&query) {
                        continue;
                    }
                    matching += 1;
                    let selected = self.preferences.github.actor_enabled(actor.id);
                    enabled += usize::from(selected);
                    let count = self
                        .data
                        .events
                        .iter()
                        .filter(|item| item.event.actor().id == actor.id)
                        .count();
                    let id = actor.id;
                    choices =
                        choices.push(selection_row(actor.login, count, selected, move |value| {
                            Message::Actor(id, value)
                        }));
                }
            }
        }
        let scope = if query.is_empty() { "all" } else { "matches" };
        let mut show = button(text(format!("Show {scope}")).size(12)).style(button::text);
        let mut hide = button(text(format!("Hide {scope}")).size(12)).style(button::text);
        if matching > 0 {
            show = show.on_press(Message::BulkSelection(true));
            hide = hide.on_press(Message::BulkSelection(false));
        }
        let body: Element<'_, Message> = if matching == 0 {
            container(
                column![
                    text("No matches").size(12),
                    button(text("Clear").size(11))
                        .on_press(Message::SubscriptionQuery(String::new()))
                        .style(button::secondary),
                ]
                .spacing(4),
            )
            .padding(8)
            .center_x(Length::Fill)
            .into()
        } else {
            choices.into()
        };
        let note = match self.subscription_tab {
            SubscriptionTab::Repositories => {
                "Owner checkbox affects all its repos, regardless of search."
            }
            SubscriptionTab::People => "Seen actors only—not account-wide subscriptions.",
            _ if self.preferences.live_github => "Counts refer to retained events in this session.",
            _ => "Counts refer to saved samples, not live activity.",
        };
        let save_status = if self.store.is_none() {
            "Session-only settings; saving is disabled."
        } else if self.save_warning.is_some() {
            "Save failed; retrying. Details in App."
        } else {
            "Saved automatically"
        };
        let toolbar = container(
            column![
                text_input(placeholder, &self.subscription_query)
                    .on_input(Message::SubscriptionQuery)
                    .style(search_style)
                    .size(12)
                    .padding([10, 12]),
                row![
                    text(format!("{enabled}/{matching} enabled"))
                        .size(10)
                        .color(MUTED)
                        .width(Length::Fill),
                    show,
                    hide
                ]
                .align_y(Alignment::Center)
                .spacing(4),
            ]
            .spacing(8),
        )
        .padding([4, 10]);
        let heading = match self.subscription_tab {
            SubscriptionTab::Repositories => "Owner / repository / event type",
            SubscriptionTab::Types => "Event type",
            SubscriptionTab::People => "Person",
        };
        let toolbar = column![
            toolbar,
            container(
                row![
                    text(heading).size(10).color(MUTED).width(Length::Fill),
                    text(self.count_noun())
                        .size(10)
                        .color(MUTED)
                        .width(COUNT_WIDTH)
                        .align_x(iced::alignment::Horizontal::Right),
                ]
                .spacing(6)
            )
            .padding([6, 12]),
            horizontal(1)
        ];
        let note = container(
            column![
                text(note).size(10).color(MUTED),
                text(save_status)
                    .size(10)
                    .color(if self.save_warning.is_some() {
                        ERROR
                    } else {
                        MUTED
                    })
            ]
            .spacing(2),
        )
        .padding([6, 10]);
        column![
            measured(toolbar, self.surface(), ContentPart::Toolbar),
            scrollable(measured(body, self.surface(), ContentPart::Body))
                .spacing(0)
                .height(Length::Fill),
            measured(note, self.surface(), ContentPart::Note),
        ]
        .height(Length::Fill)
        .into()
    }

    fn owner_tree_row(
        &self,
        owner: OwnerGroup<'_>,
        kinds: &[String],
        counts: &BTreeMap<u64, BTreeMap<&str, usize>>,
    ) -> Element<'_, Message> {
        let expanded = self.preferences.expanded_owners.contains(&owner.key);
        let selected = owner
            .repositories
            .iter()
            .filter(|repo| {
                self.preferences
                    .github
                    .repository_allowed(repo.id, &repo.full_name)
            })
            .count();
        let total = owner.repositories.len();
        let count: usize = owner
            .repositories
            .iter()
            .filter_map(|repo| counts.get(&repo.id))
            .flat_map(|counts| counts.values())
            .sum();
        let key = owner.key.clone();
        let mut description = format!("{selected}/{total} repos enabled");
        if selected > 0 && selected < total {
            description.push_str(" · mixed");
        }
        if owner.matching.len() != total {
            description.push_str(&format!(" · {} matches", owner.matching.len()));
        }
        let mut rows = column![
            container(
                column![
                    row![
                        compact_tooltip(
                            checkbox(selected == total)
                                .label(format!("{} ({selected}/{total})", owner.owner))
                                .on_toggle(move |enabled| Message::Owner(key.clone(), enabled))
                                .size(16)
                                .text_size(13)
                                .spacing(6)
                                .width(Length::Fill),
                            text(description),
                            tooltip::Position::Top,
                        ),
                        button(text(if expanded { "-" } else { "+" }).size(14))
                            .style(button::text)
                            .padding([1, 6])
                            .on_press(Message::ExpandOwner(owner.key)),
                        text(count.to_string())
                            .size(11)
                            .color(MUTED)
                            .width(COUNT_WIDTH)
                            .align_x(iced::alignment::Horizontal::Right),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                ]
                .spacing(2)
            )
            .padding([8, 12])
        ];
        if expanded {
            for repo in owner.matching {
                rows = rows.push(self.repository_tree_row(repo, kinds, counts.get(&repo.id)));
            }
        }
        rows.push(horizontal(1)).into()
    }

    fn repository_tree_row(
        &self,
        repo: &Repository,
        kinds: &[String],
        counts: Option<&BTreeMap<&str, usize>>,
    ) -> Element<'_, Message> {
        let id = repo.id;
        let expanded = self.preferences.expanded_repositories.contains(&id);
        let count: usize = counts.map(|counts| counts.values().sum()).unwrap_or(0);
        let mut rows = column![
            container(
                row![
                    checkbox(
                        self.preferences
                            .github
                            .repository_allowed(id, &repo.full_name)
                    )
                    .label(repo.name().to_owned())
                    .on_toggle(move |enabled| Message::Repository(id, enabled))
                    .size(15)
                    .text_size(12)
                    .spacing(6)
                    .width(Length::Fill),
                    button(text(if expanded { "-" } else { "+" }).size(14))
                        .style(button::text)
                        .padding([1, 6])
                        .on_press(Message::ExpandRepository(id)),
                    text(count.to_string())
                        .size(11)
                        .color(MUTED)
                        .width(COUNT_WIDTH)
                        .align_x(iced::alignment::Horizontal::Right),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
            )
            .padding(iced::Padding {
                top: 6.0,
                right: 12.0,
                bottom: 6.0,
                left: 28.0
            }),
        ];
        if expanded {
            rows = rows.push(
                container(
                    row![
                        button(text("Show types").size(11))
                            .style(button::text)
                            .on_press(Message::RepositoryKinds(id, true)),
                        button(text("Hide types").size(11))
                            .style(button::text)
                            .on_press(Message::RepositoryKinds(id, false)),
                    ]
                    .spacing(6),
                )
                .padding(iced::Padding {
                    top: 0.0,
                    right: 10.0,
                    bottom: 0.0,
                    left: 40.0,
                }),
            );
            for kind in kinds {
                let count = counts
                    .and_then(|counts| counts.get(kind.as_str()))
                    .copied()
                    .unwrap_or(0);
                let selected = self.preferences.github.repository_kind_selected(id, kind);
                let globally_enabled = self.preferences.github.kind_enabled(kind);
                let label = if globally_enabled {
                    kind.clone()
                } else {
                    format!("{kind} (global off)")
                };
                let kind = kind.clone();
                rows = rows.push(
                    container(
                        row![
                            checkbox(selected)
                                .label(label)
                                .on_toggle(move |enabled| Message::RepositoryKind(
                                    id,
                                    kind.clone(),
                                    enabled
                                ))
                                .size(14)
                                .text_size(11)
                                .spacing(6)
                                .width(Length::Fill),
                            text(count.to_string())
                                .size(11)
                                .color(MUTED)
                                .width(COUNT_WIDTH)
                                .align_x(iced::alignment::Horizontal::Right),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding(iced::Padding {
                        top: 6.0,
                        right: 12.0,
                        bottom: 6.0,
                        left: 42.0,
                    }),
                );
            }
        }
        rows.push(horizontal(1)).into()
    }

    fn count_noun(&self) -> &'static str {
        if self.preferences.live_github {
            "events"
        } else {
            "samples"
        }
    }

    fn sound_settings(&self) -> Element<'_, Message> {
        let sounds = &self.preferences.sounds;
        let mut content = column![
            text("Sounds").size(13),
            checkbox(sounds.enabled)
                .label("Enable event sounds (off by default)")
                .on_toggle(Message::SoundEnabled)
                .text_size(12),
            text("Only new live events play sounds. Restored events and duplicate receipts never play.")
                .size(11)
                .color(MUTED),
            pick_list(
                [SoundMode::AllEvents, SoundMode::PerEventType],
                Some(sounds.mode),
                Message::SoundMode,
            )
            .text_size(12),
        ]
        .spacing(8);
        match sounds.mode {
            SoundMode::AllEvents => {
                content = content.push(self.sound_path_row(SoundTarget::All));
            }
            SoundMode::PerEventType => {
                content = content.push(
                    text("Event types without an assigned sound stay silent.")
                        .size(11)
                        .color(MUTED),
                );
                for kind in self.data.event_types() {
                    content = content.push(
                        column![
                            text(kind.clone()).size(12).width(Length::Fill),
                            self.sound_path_row(SoundTarget::Kind(kind)),
                        ]
                        .spacing(4),
                    );
                }
            }
        }
        content = content.push(
            text("Preview plays the selected file even when event sounds are disabled.")
                .size(11)
                .color(MUTED),
        );
        if let Some(warning) = &self.sound_warning {
            content = content.push(text(warning).size(12).color(ERROR));
        }
        content.into()
    }

    fn sound_path_row(&self, target: SoundTarget) -> Element<'_, Message> {
        let path = match &target {
            SoundTarget::All => self.preferences.sounds.global.as_ref(),
            SoundTarget::Kind(kind) => self.preferences.sounds.per_type.get(kind),
        }
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
        let has_path = !path.trim().is_empty();
        let input_target = target.clone();
        row![
            text_input("No sound assigned", &path)
                .on_input(move |path| Message::SoundPath(input_target.clone(), path))
                .size(12)
                .width(Length::Fill),
            button(text("Browse").size(12))
                .on_press_maybe((!self.sound_picking).then(|| Message::PickSound(target.clone())))
                .style(button::secondary),
            button(text("Preview").size(12))
                .on_press_maybe(
                    (has_path && !self.sound_playing)
                        .then(|| Message::PreviewSound(target.clone()))
                )
                .style(button::secondary),
            button(text("Clear").size(12))
                .on_press_maybe(has_path.then(|| Message::SoundPath(target, String::new())))
                .style(button::text),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    }

    fn application_settings(&self) -> Element<'_, Message> {
        let captured = self
            .data
            .events
            .iter()
            .filter(|item| item.origin == gh_ticker::sources::github::EventOrigin::Captured)
            .count();
        let synthetic = self.data.events.len() - captured;
        let mut content = column![
            toggler(self.preferences.activity_enabled).label("Activity enabled").on_toggle(Message::ActivityEnabled).text_size(12),
            checkbox(self.preferences.live_github).label("Live GitHub through gh").on_toggle(Message::LiveGithub).text_size(12),
            text(if self.preferences.live_github { self.github.status() } else { format!("{captured} captured and {synthetic} synthetic samples. No network requests.") }).size(11).color(MUTED),
            text("GitHub CLI").size(13),
            text("Uses your existing gh login for github.com. No separate token storage.").size(11).color(MUTED),
            button(text("Refresh account and repositories").size(12)).padding([4,7]).on_press_maybe(self.preferences.live_github.then_some(Message::RefreshGithub)).style(button::secondary),
            text("Overlay").size(13),
            text("Drag the drag bar to move. Resize with edges or the resize grip; Fit restores automatic height. Startup returns to the activity feed; subscriptions and sizes are kept.").size(11).color(MUTED),
            button(text("Open debug window").size(12)).padding([4,7]).on_press(Message::Debug).style(button::secondary),
            button(text("Reset position").size(12)).padding([4,7]).on_press(Message::ResetPosition).style(button::secondary),
        ].spacing(8);
        if self.preferences.live_github {
            content = content.push(row![text("Minimum interval").size(13), pick_list(gh_ticker::sources::github::live::PollInterval::OPTIONS, Some(self.preferences.poll_interval), Message::PollInterval).text_size(13)].spacing(10).align_y(Alignment::Center))
                .push(text(format!("Server intervals, rate limits, and queue length may slow polling. Feeds can lag 30s–6h. Shows {HISTORY_PAGE_SIZE} unique events/page with a separate 2,000-event cache; SQLite keeps all received payloads without pruning.")).size(12).color(MUTED));
            if let Some(problem) = self.github.problem() {
                content = content.push(text(problem).size(12).color(ERROR));
            }
        }
        content = content.push(text("Event archive: events.sqlite3 in the application data directory; --mock uses mock-events.sqlite3. Includes repeated receipts and may contain private activity. No automatic deletion.").size(11).color(MUTED));
        for warning in self
            .warning
            .iter()
            .chain(self.save_warning.iter())
            .chain(self.archive_warning.iter())
            .chain(self.history_warning.iter())
        {
            content = content.push(text(warning).size(12).color(ERROR));
        }
        content = content.push(self.sound_settings());
        content = content.push(
            button(text("Quit GH Ticker").size(12))
                .padding([4, 7])
                .on_press(Message::Quit)
                .style(button::danger),
        );
        scrollable(measured(
            container(content).padding([6, 10]),
            self.surface(),
            ContentPart::Body,
        ))
        .spacing(0)
        .height(Length::Fill)
        .into()
    }
}

fn measured<'a>(
    content: impl Into<Element<'a, Message>>,
    surface: Surface,
    part: ContentPart,
) -> Element<'a, Message> {
    sensor(content)
        .key((surface, part))
        .anticipate(f32::MAX)
        .on_show(move |size| Message::Measured(surface, part, size))
        .on_resize(move |size| Message::Measured(surface, part, size))
        .into()
}

pub(super) fn theme() -> iced::Theme {
    iced::Theme::custom(
        "Activity".to_owned(),
        iced::theme::Palette {
            background: GROUND,
            text: INK,
            primary: BLUE,
            danger: ERROR,
            ..iced::Theme::Dark.palette()
        },
    )
}

fn tab_style(selected: bool, status: button::Status) -> button::Style {
    button::Style {
        background: (selected
            || matches!(status, button::Status::Hovered | button::Status::Pressed))
        .then_some(HEADER.into()),
        text_color: if selected { BLUE } else { INK },
        border: iced::Border {
            radius: 3.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn search_style(theme: &iced::Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        placeholder: MUTED,
        ..text_input::default(theme, status)
    }
}

fn selection_row<'a>(
    label: String,
    count: usize,
    enabled: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        container(
            row![
                checkbox(enabled)
                    .label(label)
                    .on_toggle(on_toggle)
                    .size(16)
                    .text_size(12)
                    .spacing(6)
                    .width(Length::Fill),
                text(count.to_string())
                    .size(11)
                    .color(MUTED)
                    .width(COUNT_WIDTH)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        )
        .padding([8, 12]),
        horizontal(1),
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_tab_is_unframed_text_until_hovered() {
        let idle = tab_style(false, button::Status::Active);
        assert!(idle.background.is_none());
        assert_eq!(idle.border.width, 0.0);
        assert!(
            tab_style(false, button::Status::Hovered)
                .background
                .is_some()
        );
        assert!(
            tab_style(false, button::Status::Pressed)
                .background
                .is_some()
        );
    }

    #[test]
    fn selected_tab_stays_highlighted_without_hover() {
        let selected = tab_style(true, button::Status::Active);
        assert!(selected.background.is_some());
        assert_eq!(selected.text_color, BLUE);
    }
}
