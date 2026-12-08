use gh_ticker::sound::{SoundMode, SoundTarget};
use gh_ticker::sources::github::{
    Filters, Repository,
    owners::{OwnerGroup, group_repositories},
};
use iced::{
    Alignment, Color, Element, Length, Point, mouse,
    widget::{
        button, column, container, mouse_area, pick_list, row, rule::horizontal, scrollable,
        sensor, svg, text, text_input, toggler, tooltip,
    },
};
use std::collections::BTreeMap;

use super::components::{search, selection_row, tab_style, table_header, theme};
use super::{
    App, BAR_HEIGHT, FEED_SCROLL_ID, FilterAction, HISTORY_PAGE_SIZE, Message, Page,
    SubscriptionTab, arrival, event_icon,
    stable_column::StableColumn,
    subscription_control::{self, action, check, eye, focusable},
};
use gh_ticker::sources::github::drilldown::{Grouping, groups};
use gh_ticker::window_layout::{ContentPart, FOOTER_HEIGHT, OUTER_INSET, Surface};

const INK: Color = Color::from_rgb8(231, 237, 245);
const MUTED: Color = Color::from_rgb8(164, 180, 200);
const BLUE: Color = Color::from_rgb8(130, 184, 248);
const HEADER: Color = Color::from_rgb8(27, 43, 64);
const GRIP_SIZE: f32 = 14.0;
const FOOTER_INSET: f32 = 8.0;

const GROUND: Color = Color::from_rgb8(17, 25, 35);
const ERROR: Color = Color::from_rgb8(255, 170, 160);
const COUNT_WIDTH: f32 = 40.0;

// Disabled siblings remain in the counts, but cannot make a bulk toggle
// permanently mixed or prevent a reachable watch-off action.
struct OwnerToggleState {
    shown: bool,
    mixed: bool,
    watch_on: bool,
}

impl OwnerToggleState {
    fn new(shown: usize, eligible: usize, watched: usize) -> Self {
        Self {
            shown: eligible > 0 && shown == eligible,
            mixed: shown > 0 && shown < eligible,
            watch_on: watched == 0,
        }
    }
}

#[derive(Debug, Default, PartialEq)]
struct OwnerStats {
    total: usize,
    selected: usize,
    watched: usize,
    eligible: usize,
    count: usize,
}

fn owner_stats<'a>(
    repositories: impl IntoIterator<Item = &'a Repository>,
    filters: &Filters,
    counts: &BTreeMap<u64, BTreeMap<&str, usize>>,
) -> BTreeMap<String, OwnerStats> {
    let mut owners: BTreeMap<String, OwnerStats> = BTreeMap::new();
    for repo in repositories {
        let stats = owners.entry(repo.owner().to_ascii_lowercase()).or_default();
        stats.total += 1;
        stats.selected += usize::from(filters.repository_allowed(repo.id, &repo.full_name));
        stats.watched += usize::from(filters.repository_watched(repo.id, &repo.full_name));
        stats.eligible += usize::from(filters.repository_participating(repo.id, &repo.full_name));
        stats.count += counts
            .get(&repo.id)
            .map(|counts| counts.values().sum::<usize>())
            .unwrap_or(0);
    }
    owners
}

// Use full-catalog watch state so a watched child keeps its owner in the first
// section even when search only matches an unwatched sibling.
fn filter_owner_groups<'a>(
    catalog: &'a [Repository],
    query: &str,
    stats: &BTreeMap<String, OwnerStats>,
    pinned: Option<&BTreeMap<String, bool>>,
) -> [Vec<OwnerGroup<'a>>; 2] {
    let (watched, unwatched): (Vec<_>, Vec<_>) = group_repositories(catalog, query)
        .into_iter()
        .partition(|owner| {
            pinned
                .and_then(|pins| pins.get(&owner.key))
                .copied()
                .unwrap_or(stats[&owner.key].watched > 0)
        });
    let mut groups = [watched, unwatched];
    for owners in &mut groups {
        // Keep checked/mixed owners before entirely unchecked owners, preserving
        // alphabetical order within each state.
        owners.sort_by_key(|owner| stats[&owner.key].selected == 0);
    }
    groups
}

fn filter_repository_groups<'a>(
    repositories: impl IntoIterator<Item = &'a Repository>,
    filters: &Filters,
) -> [Vec<&'a Repository>; 2] {
    let (shown, hidden): (Vec<_>, Vec<_>) = repositories
        .into_iter()
        .partition(|repo| filters.repository_allowed(repo.id, &repo.full_name));
    [shown, hidden]
}

fn compact_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl Into<iced::widget::Text<'a>>,
    position: tooltip::Position,
) -> iced::widget::Tooltip<'a, Message> {
    tooltip(content, label.into().size(11), position).padding(8)
}

impl App {
    pub fn view(&self, id: iced::window::Id) -> Element<'_, Message> {
        let content = if self.debug_window == Some(id) {
            self.debug_view()
        } else if self.window == Some(id) {
            self.ticker_view()
        } else {
            container(text("")).into()
        };
        let inset = if self.window == Some(id) {
            0.0
        } else {
            OUTER_INSET
        };
        container(content)
            .padding(inset)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(GROUND.into()),
                text_color: Some(INK),
                ..Default::default()
            })
            .into()
    }

    fn ticker_view(&self) -> Element<'_, Message> {
        let collapsed = self.preferences.collapsed;
        let content = if collapsed {
            column![container(self.status_footer(true)).padding(OUTER_INSET)]
        } else {
            let drag = mouse_area(container(text("")).width(Length::Fill).height(BAR_HEIGHT))
                .on_press(Message::Drag)
                .interaction(mouse::Interaction::Grab);
            let drag_bar = container(
                row![
                    drag,
                    compact_tooltip(
                        button(text("-").size(14))
                            .width(BAR_HEIGHT)
                            .height(BAR_HEIGHT)
                            .padding(0)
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
            column![
                drag_bar,
                subscription_control::focus_scope(
                    container(column![
                        self.context_header(),
                        match self.page {
                            Page::Activity => self.activity_feed(),
                            Page::Subscriptions => self.subscriptions_page(),
                            Page::Settings => self.application_settings(),
                        },
                        self.status_footer(false)
                    ])
                    .padding(iced::Padding {
                        top: 0.0,
                        right: OUTER_INSET,
                        bottom: OUTER_INSET,
                        left: OUTER_INSET,
                    })
                    .height(Length::Fill)
                ),
            ]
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
        let label = if collapsed {
            self.collapsed_event_label()
        } else {
            self.collection_wait_status(now).unwrap_or_default()
        };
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
        controls = controls.push(status);
        if collapsed {
            controls = controls.push(compact_tooltip(
                button(text("+").size(15))
                    .padding([2, 8])
                    .on_press(Message::ToggleCollapsed)
                    .style(button::text),
                "Expand",
                tooltip::Position::Top,
            ));
        }
        if !collapsed {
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
            let origin = Point::new(
                self.actual_size.width - OUTER_INSET - FOOTER_INSET - GRIP_SIZE,
                self.actual_size.height - OUTER_INSET - (FOOTER_HEIGHT - 1.0 + GRIP_SIZE) / 2.0,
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
                    text(event.title()).size(13).width(Length::Fill),
                    row![
                        text(event.repository_name())
                            .size(11)
                            .color(MUTED)
                            .width(Length::Fill),
                        compact_tooltip(
                            text(format!(
                                "{}{}",
                                if event.occurred_at().is_none() {
                                    "Observed "
                                } else {
                                    ""
                                },
                                gh_ticker::event_time::detail_label(event.sort_at(), &now)
                            ))
                            .size(11)
                            .color(INK),
                            text(gh_ticker::event_time::tooltip(event, item.origin)),
                            tooltip::Position::Top,
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .extend(event.source_updated_at().map(|updated| {
                    text(format!("Source updated {updated}"))
                        .size(11)
                        .color(MUTED)
                        .into()
                }))
                .spacing(4)
                .width(Length::Fill),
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
                    std::time::Instant::now()
                        .saturating_duration_since(*start)
                        .as_secs_f32()
                        / arrival::DURATION.as_secs_f32(),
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
            } else if !self.show_all_events {
                ("Show All", Message::ToggleOlderEvents)
            } else {
                ("Reset filters", Message::ResetFilters)
            };
            container(
                column![
                    text(if self.preferences.activity_enabled {
                        if !self.show_all_events && !has_view {
                            "No activity in the last 24 hours"
                        } else {
                            "No activity to show"
                        }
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
        content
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

    fn context_header(&self) -> Element<'_, Message> {
        let (placeholder, query, on_input): (&str, &str, fn(String) -> Message) = match self.page {
            Page::Activity => (
                "Search activity: title, repo, person, or type…",
                &self.query,
                Message::Filter,
            ),
            Page::Subscriptions => (
                match self.subscription_tab {
                    SubscriptionTab::Repositories => "Search filters: repositories…",
                    SubscriptionTab::Types => "Search filters: event types…",
                    SubscriptionTab::People => "Search filters: seen actors…",
                },
                &self.subscription_query,
                Message::SubscriptionQuery,
            ),
            Page::Settings => (
                "Search settings (highlights; all controls stay visible)…",
                &self.settings_query,
                Message::SettingsQuery,
            ),
        };
        let mut search = row![search(placeholder, query, on_input)]
            .spacing(6)
            .align_y(Alignment::Center);
        if !query.is_empty() {
            search = search.push(action(
                button(text("Clear").size(12)).style(button::text),
                on_input(String::new()),
            ));
        }
        let mut tabs = row![].spacing(6).align_y(Alignment::Center);
        if self.controls_page().is_some() {
            tabs = tabs.push(action(
                button(text("Back to activity").size(11))
                    .padding([6, 4])
                    .style(button::text),
                Message::Back,
            ));
        }
        for (page, label, message) in [
            (Page::Subscriptions, "Filters", Message::Subscriptions),
            (Page::Settings, "Settings", Message::Settings),
        ] {
            tabs = tabs.push(action(
                button(text(label).size(12))
                    .padding([6, 9])
                    .style(move |_, status| tab_style(self.page == page, status)),
                message,
            ));
        }
        if self.page == Page::Activity {
            tabs = tabs.push(
                container(action(
                    button(
                        text(if self.show_all_events {
                            "Hide Older"
                        } else {
                            "Show All"
                        })
                        .size(11),
                    )
                    .padding([4, 6])
                    .style(button::text),
                    Message::ToggleOlderEvents,
                ))
                .align_right(Length::Fill),
            );
        }
        let mut header = column![search, tabs].spacing(4);
        if self.page == Page::Activity
            && let Some(repo) = self
                .discovery_notices
                .first(&self.data.repositories, &self.preferences.github)
        {
            header = header.push(super::inline_notice::inline_notice(
                format!("New repository: {}.", repo.full_name),
                super::discovery_notice::can_watch(repo, &self.preferences.github).then_some((
                    Message::WatchDiscovery(repo.id),
                    "Start collecting repository activity",
                )),
                Message::DismissDiscovery(repo.id),
            ));
        }
        if self.page == Page::Activity && self.drill.is_active() {
            header = header.push(self.view_facets());
        }
        if self.page == Page::Settings
            && !self.settings_query.trim().is_empty()
            && self.settings_match_count == Some(0)
        {
            header = header.push(text("No matching settings").size(11).color(MUTED));
        }
        measured(
            container(header).padding([6, 10]),
            self.surface(),
            if self.page == Page::Activity {
                ContentPart::Toolbar
            } else {
                ContentPart::SettingsHeader
            },
        )
    }

    fn subscriptions_page(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6);
        for (tab, label) in [
            (SubscriptionTab::Repositories, "Repos"),
            (SubscriptionTab::Types, "Event types"),
            (SubscriptionTab::People, "People"),
        ] {
            tabs = tabs.push(action(
                button(text(label).size(12))
                    .padding([6, 9])
                    .style(move |_, status| tab_style(self.subscription_tab == tab, status)),
                Message::OpenTab(tab),
            ));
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
        match self.subscription_tab {
            SubscriptionTab::Repositories => {
                // Search and disabled-row visibility must not narrow owner-wide state.
                let stats = owner_stats(&self.data.repositories, &self.preferences.github, &counts);
                let catalog: Vec<_> = self
                    .data
                    .repositories
                    .iter()
                    .filter(|repo| {
                        self.show_disabled
                            || self
                                .preferences
                                .github
                                .repository_participating(repo.id, &repo.full_name)
                    })
                    .cloned()
                    .collect();
                let mut owner_choices = StableColumn::new();
                for (label, owners) in
                    ["Watched", "Unwatched"]
                        .into_iter()
                        .zip(filter_owner_groups(
                            &catalog,
                            &query,
                            &stats,
                            Some(&self.filter_watch_positions),
                        ))
                {
                    if owners.is_empty() {
                        continue;
                    }
                    owner_choices = owner_choices.push(
                        (0, label.to_owned()),
                        container(text(label).size(11).color(MUTED)).padding([8, 12]),
                    );
                    for owner in owners {
                        matching += owner.matching.len();
                        let stats = &stats[&owner.key];
                        owner_choices = owner_choices.push(
                            (1, owner.key.clone()),
                            self.owner_tree_row(owner, stats, &kinds, &counts),
                        );
                    }
                }
                choices = choices.push(owner_choices);
            }
            SubscriptionTab::Types => {
                for kind in self.data.event_types() {
                    if !kind.to_lowercase().contains(&query) {
                        continue;
                    }
                    matching += 1;
                    let selected = self.preferences.github.kind_enabled(&kind);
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
                    let count = self
                        .data
                        .events
                        .iter()
                        .filter(|item| item.event.actor().is_some_and(|known| known.id == actor.id))
                        .count();
                    let id = actor.id;
                    choices =
                        choices.push(selection_row(actor.login, count, selected, move |value| {
                            Message::Actor(id, value)
                        }));
                }
            }
        }
        let body: Element<'_, Message> = if matching == 0 {
            container(
                column![
                    text("No matches").size(12),
                    action(
                        button(text("Clear").size(11)).style(button::secondary),
                        Message::SubscriptionQuery(String::new()),
                    ),
                ]
                .spacing(4),
            )
            .padding(8)
            .center_x(Length::Fill)
            .into()
        } else {
            choices.into()
        };
        let toolbar = container(self.subscription_actions())
            .align_right(Length::Fill)
            .padding([4, 10]);
        let heading = match self.subscription_tab {
            SubscriptionTab::Repositories => "Owner / repository / event type",
            SubscriptionTab::Types => "Event type",
            SubscriptionTab::People => "Person",
        };
        let toolbar = column![toolbar, table_header(heading, self.count_noun())];
        column![
            measured(toolbar, self.surface(), ContentPart::Toolbar),
            scrollable(measured(body, self.surface(), ContentPart::Body))
                .spacing(0)
                .height(Length::Fill),
        ]
        .height(Length::Fill)
        .into()
    }

    fn subscription_action_options(&self) -> Vec<FilterAction> {
        let matches = !self.subscription_query.trim().is_empty();
        let mut options = vec![FilterAction::Show(matches), FilterAction::Hide(matches)];
        if self.subscription_tab == SubscriptionTab::Repositories {
            options.extend([
                FilterAction::Unwatch(matches),
                FilterAction::Enable(matches),
                FilterAction::Disable(matches),
                FilterAction::ShowDisabled(!self.show_disabled),
            ]);
        }
        options
    }

    fn subscription_actions(&self) -> Element<'_, Message> {
        let mut menu = column![action(
            button(
                text(if self.filter_actions_open {
                    "Close actions"
                } else {
                    "Actions"
                })
                .size(12)
            )
            .padding([6, 10]),
            Message::ToggleFilterActions,
        )]
        .align_x(Alignment::End)
        .spacing(2);
        if self.filter_actions_open {
            let mut choices = column![].spacing(0);
            for choice in self.subscription_action_options() {
                choices = choices.push(action(
                    button(container(text(choice.to_string()).size(12)).width(Length::Fill))
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(button::text),
                    Message::FilterAction(choice),
                ));
            }
            menu =
                menu.push(
                    container(choices)
                        .padding(2)
                        .width(180)
                        .style(|_| container::Style {
                            background: Some(HEADER.into()),
                            border: iced::Border {
                                color: MUTED.scale_alpha(0.4),
                                width: 1.0,
                                radius: 3.0.into(),
                            },
                            ..Default::default()
                        }),
                );
        }
        menu.into()
    }

    fn owner_tree_row(
        &self,
        owner: OwnerGroup<'_>,
        stats: &OwnerStats,
        kinds: &[String],
        counts: &BTreeMap<u64, BTreeMap<&str, usize>>,
    ) -> Element<'_, Message> {
        let expanded = self.preferences.expanded_owners.contains(&owner.key);
        let filters = &self.preferences.github;
        let OwnerStats {
            total,
            selected,
            watched,
            eligible,
            count,
        } = *stats;
        let participating = filters.owner_participating(&owner.key);
        let key = owner.key.clone();
        let toggle = OwnerToggleState::new(selected, eligible, watched);
        let display_mixed = toggle.mixed;
        let watch_mixed = watched > 0 && watched < total;
        let mut description = format!(
            "{selected}/{total} shown{} · {watched}/{total} watched{}",
            if display_mixed { " · mixed" } else { "" },
            if watch_mixed { " · mixed" } else { "" }
        );
        if owner.matching.len() != total {
            description.push_str(&format!(" · {} matches", owner.matching.len()));
        }
        let mut rows = StableColumn::new().push(
            (0, 0),
            container(
                column![
                    row![
                        compact_tooltip(
                            display_check_icon(
                                owner.owner.clone(),
                                toggle.shown,
                                display_mixed,
                                watched > 0,
                                participating,
                                move |shown| Message::Owner(key.clone(), shown),
                            ),
                            text(format!(
                                "{}. {description}",
                                display_action(toggle.shown, display_mixed)
                            )),
                            tooltip::Position::Top,
                        ),
                        expansion_control(
                            &owner.owner,
                            expanded,
                            watched > 0,
                            participating,
                            Message::ExpandOwner(owner.key.clone()),
                        ),
                        text(count.to_string())
                            .size(11)
                            .color(MUTED)
                            .width(COUNT_WIDTH)
                            .align_x(iced::alignment::Horizontal::Right),
                        watch_control(
                            watched == total,
                            watch_mixed,
                            participating,
                            Message::OwnerWatch(owner.key.clone(), toggle.watch_on)
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                ]
                .spacing(2),
            )
            .padding([6, 12]),
        );
        if expanded {
            for (section, (label, repositories)) in ["Shown", "Hidden"]
                .into_iter()
                .zip(filter_repository_groups(owner.matching, filters))
                .enumerate()
            {
                if repositories.is_empty() {
                    continue;
                }
                rows = rows.push(
                    (1, section as u64),
                    container(text(label).size(10).color(MUTED)).padding(iced::Padding {
                        top: 6.0,
                        right: 12.0,
                        bottom: 2.0,
                        left: 28.0,
                    }),
                );
                for repo in repositories {
                    rows = rows.push(
                        (2, repo.id),
                        self.repository_tree_row(repo, kinds, counts.get(&repo.id)),
                    );
                }
            }
        }
        rows.push((3, 0), horizontal(1)).into()
    }

    fn repository_tree_row(
        &self,
        repo: &Repository,
        kinds: &[String],
        counts: Option<&BTreeMap<&str, usize>>,
    ) -> Element<'_, Message> {
        let id = repo.id;
        let participating = self
            .preferences
            .github
            .repository_participating(id, &repo.full_name);
        let watched = self
            .preferences
            .github
            .repository_watched(id, &repo.full_name);
        let expanded = self.preferences.expanded_repositories.contains(&id);
        let count: usize = counts.map(|counts| counts.values().sum()).unwrap_or(0);
        let mut rows = column![
            container(
                row![
                    display_check_icon(
                        repo.name().to_owned(),
                        self.preferences
                            .github
                            .repository_allowed(id, &repo.full_name),
                        false,
                        watched,
                        participating,
                        move |shown| Message::Repository(id, shown),
                    ),
                    expansion_control(
                        repo.name(),
                        expanded,
                        watched,
                        participating,
                        Message::ExpandRepository(id),
                    ),
                    text(count.to_string())
                        .size(11)
                        .color(MUTED)
                        .width(COUNT_WIDTH)
                        .align_x(iced::alignment::Horizontal::Right),
                    watch_control(
                        watched,
                        false,
                        participating,
                        Message::RepositoryWatch(id, !watched)
                    ),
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
                        action(
                            button(text("Show types").size(11)).style(button::text),
                            participating.then_some(Message::RepositoryKinds(id, true)),
                        ),
                        action(
                            button(text("Hide types").size(11)).style(button::text),
                            participating.then_some(Message::RepositoryKinds(id, false)),
                        ),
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
                            display_check(
                                label,
                                selected,
                                false,
                                watched,
                                participating,
                                move |shown| Message::RepositoryKind(id, kind.clone(), shown)
                            ),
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

    fn setting<'a>(
        &self,
        label: &str,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        super::settings_search::row(&self.settings_query, label, content)
    }

    fn sound_settings(&self) -> Element<'_, Message> {
        let sounds = &self.preferences.sounds;
        let mut content = column![
            self.setting("Sounds", text("Sounds").size(13)),
            self.setting("Enable event sounds (off by default)", settings_toggle(
                "Enable event sounds (off by default)",
                sounds.enabled,
                Message::SoundEnabled,
            )),
            text("Only new live events play sounds. Restored events and duplicate receipts never play.")
                .size(11)
                .color(MUTED),
            row![
                self.setting("Sound mode", text("Sound mode").size(12)),
                pick_list(
                    [SoundMode::AllEvents, SoundMode::PerEventType],
                    Some(sounds.mode),
                    Message::SoundMode,
                )
                .text_size(12)
                .padding([6, 10])
                .width(180),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(12);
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
                        .spacing(6),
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
        let label = match &target {
            SoundTarget::All => "All event sounds: file Browse Preview Clear".to_owned(),
            SoundTarget::Kind(kind) => format!("{kind} sound: file Browse Preview Clear"),
        };
        self.setting(
            &label,
            row![
                text_input("No sound assigned", &path)
                    .on_input(move |path| Message::SoundPath(input_target.clone(), path))
                    .size(12)
                    .padding([6, 10])
                    .width(Length::Fill),
                action(
                    button(text("Browse").size(12))
                        .padding([6, 10])
                        .style(button::secondary),
                    (!self.sound_picking).then(|| Message::PickSound(target.clone())),
                ),
                action(
                    button(text("Preview").size(12))
                        .padding([6, 10])
                        .style(button::secondary),
                    (has_path && !self.sound_playing)
                        .then(|| Message::PreviewSound(target.clone())),
                ),
                action(
                    button(text("Clear").size(12))
                        .padding([6, 10])
                        .style(button::text),
                    has_path.then(|| Message::SoundPath(target, String::new())),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        )
    }

    fn application_settings(&self) -> Element<'_, Message> {
        let captured = self
            .data
            .events
            .iter()
            .filter(|item| item.origin == gh_ticker::sources::github::EventOrigin::Captured)
            .count();
        let synthetic = self.data.events.len() - captured;
        let mut activity =
            column![
            self.setting("Activity & GitHub", text("Activity & GitHub").size(13)),
            self.setting("Activity enabled", settings_toggle(
                "Activity enabled",
                self.preferences.activity_enabled,
                Message::ActivityEnabled,
            )),
            self.setting("Live GitHub over HTTPS", settings_toggle(
                "Live GitHub over HTTPS",
                self.preferences.live_github,
                Message::LiveGithub,
            )),
            text(if self.preferences.live_github {
                self.github.status()
            } else {
                format!(
                    "{captured} captured and {synthetic} synthetic samples. No network requests."
                )
            })
            .size(11)
            .color(MUTED),
            row![
                text("Uses a GitHub token from the OS credential store or GH_TICKER_TOKEN. Restart after replacing it.")
                    .size(11)
                    .color(MUTED)
                    .width(Length::Fill),
                self.setting("Refresh account and repositories authentication login", action(
                    button(text("Refresh account and repositories").size(12))
                        .padding([6, 10])
                        .style(button::secondary),
                    self.preferences
                        .live_github
                        .then_some(Message::RefreshGithub),
                )),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
            .spacing(12);
        if self.preferences.live_github {
            activity = activity.push(
                row![
                    self.setting("Minimum interval polling", text("Minimum interval").size(12)),
                    pick_list(
                        gh_ticker::sources::github::live::PollInterval::OPTIONS,
                        Some(self.preferences.poll_interval),
                        Message::PollInterval,
                    )
                    .text_size(12)
                    .padding([6, 10])
                    .width(180),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .push(text(format!("Server intervals, rate limits, and queue length may slow polling. Feeds can lag 30s–6h. Shows the latest {HISTORY_PAGE_SIZE} unique events with a separate 2,000-event cache; SQLite keeps all received payloads without pruning.")).size(11).color(MUTED));
            if let Some(problem) = self.github.problem() {
                activity = activity.push(text(problem).size(12).color(ERROR));
            }
        }
        let overlay = column![
            self.setting("Overlay", text("Overlay").size(13)),
            row![
                text("Drag the drag bar to move. Resize with edges or the resize grip.")
                    .size(11)
                    .color(MUTED)
                    .width(Length::Fill),
                self.setting(
                    "Reset position window geometry",
                    action(
                        button(text("Reset position").size(12))
                            .padding([6, 10])
                            .style(button::secondary),
                        Message::ResetPosition,
                    )
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text("Startup returns to the activity feed; subscriptions and sizes are kept.")
                .size(11)
                .color(MUTED),
        ]
        .spacing(12);
        let mut diagnostics = column![
            row![
                self.setting("Diagnostics & storage", text("Diagnostics & storage").size(13)),
                self.setting("Open debug window errors", action(
                    button(text("Open debug window").size(12))
                        .padding([6, 10])
                        .style(button::secondary),
                    Message::Debug,
                )),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            self.setting("Event archive SQLite storage privacy", text("Event archive: events.sqlite3 in the application data directory; --mock uses mock-events.sqlite3. Includes repeated receipts and may contain private activity. No automatic deletion.")
                .size(11)
                .color(MUTED)),
        ]
        .spacing(12);
        for warning in self
            .warning
            .iter()
            .chain(self.save_warning.iter())
            .chain(self.archive_warning.iter())
            .chain(self.history_warning.iter())
        {
            diagnostics = diagnostics.push(text(warning).size(12).color(ERROR));
        }
        let content = column![
            activity,
            settings_separator(),
            self.sound_settings(),
            settings_separator(),
            overlay,
            settings_separator(),
            diagnostics,
            settings_separator(),
            self.setting(
                "Quit GH Ticker",
                action(
                    button(text("Quit GH Ticker").size(12).color(MUTED))
                        .padding([6, 10])
                        .style(button::text),
                    Message::Quit,
                )
            ),
        ]
        // Twelve pixels either side of each rule separates sections by 24px.
        .spacing(12)
        .width(Length::Fill);
        scrollable(measured(
            container(container(content).max_width(760))
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .padding([20, 24]),
            self.surface(),
            ContentPart::Body,
        ))
        .id(super::settings_search::SCROLL)
        .spacing(0)
        .height(Length::Fill)
        .into()
    }
}

// Keep the three boolean settings visually and behaviorally consistent. The
// existing wrapper adds keyboard activation without replacing native togglers.
fn settings_toggle<'a>(
    label: &'a str,
    enabled: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let activation = on_toggle(!enabled);
    row![
        text(label).size(12).width(Length::Fill),
        focusable(toggler(enabled).size(18).on_toggle(on_toggle), activation),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

fn settings_separator<'a>() -> Element<'a, Message> {
    horizontal(1)
        .style(|_| iced::widget::rule::Style {
            color: HEADER,
            radius: 0.0.into(),
            fill_mode: iced::widget::rule::FillMode::Full,
            snap: true,
        })
        .into()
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

// Dim only the display label/control, never the restore or watch actions.
// `check` already uses 0.8 for off labels; avoid multiplying that alpha twice.
fn display_check<'a>(
    label: String,
    selected: bool,
    mixed: bool,
    watched: bool,
    participating: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    if !participating {
        return container(text(label).size(12).color(INK.scale_alpha(0.6)))
            .padding([4, 6])
            .width(Length::Fill)
            .into();
    }
    let control: Element<'a, Message> = compact_tooltip(
        check(label, selected, mixed, on_toggle),
        display_action(selected, mixed),
        tooltip::Position::Bottom,
    )
    .into();
    display_style(control, watched)
}

fn display_check_icon<'a>(
    label: String,
    selected: bool,
    mixed: bool,
    watched: bool,
    participating: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    if !participating {
        return container(text("–").size(12).color(INK.scale_alpha(0.6)))
            .width(30)
            .padding([4, 6])
            .into();
    }
    display_style(
        subscription_control::check_icon(label, selected, mixed, on_toggle),
        watched,
    )
}

fn expansion_control<'a>(
    label: &str,
    expanded: bool,
    watched: bool,
    participating: bool,
    message: Message,
) -> Element<'a, Message> {
    let label = text(format!("{} {label}", if expanded { "−" } else { "+" })).size(12);
    let label = if !participating {
        label.color(INK.scale_alpha(0.6))
    } else if !watched {
        label.color(INK.scale_alpha(0.65))
    } else {
        label.color(INK)
    };
    action(
        button(label.width(Length::Fill))
            .width(Length::Fill)
            .style(button::text)
            .padding([4, 6]),
        message,
    )
}

fn display_style(control: Element<'_, Message>, watched: bool) -> Element<'_, Message> {
    if !watched {
        let muted =
            iced::Theme::custom_with_fn("Unwatched display", theme().palette(), |palette| {
                let mut extended = iced::theme::palette::Extended::generate(palette);
                extended.background.base.text = extended.background.base.text.scale_alpha(0.65);
                extended
            });
        iced::widget::themer(Some(muted), control).into()
    } else {
        control
    }
}

fn display_action(shown: bool, mixed: bool) -> &'static str {
    if shown && !mixed {
        "Hide activity"
    } else {
        "Show activity"
    }
}

fn watch_control<'a>(
    watched: bool,
    mixed: bool,
    participating: bool,
    message: Message,
) -> Element<'a, Message> {
    if participating {
        eye(watched, mixed, message)
    } else {
        compact_tooltip(
            text("Watch off").size(11).color(INK.scale_alpha(0.8)),
            "Disabled; enable participation to change watching",
            tooltip::Position::Bottom,
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_menu_labels_scope_and_never_offers_people_or_type_watch_actions() {
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        for (query, scope) in [("", "all"), ("  ", "all"), ("iced-rs/book", "matches")] {
            app.subscription_query = query.into();
            for tab in [
                SubscriptionTab::Repositories,
                SubscriptionTab::Types,
                SubscriptionTab::People,
            ] {
                app.subscription_tab = tab;
                let labels: Vec<_> = app
                    .subscription_action_options()
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                assert_eq!(
                    &labels[..2],
                    &[format!("Show {scope}"), format!("Hide {scope}")]
                );
                if tab == SubscriptionTab::Repositories {
                    assert_eq!(
                        &labels[2..],
                        &[
                            format!("Unwatch {scope}"),
                            format!("Enable {scope}"),
                            format!("Disable {scope}"),
                            "Show disabled".into(),
                        ]
                    );
                } else {
                    assert_eq!(labels.len(), 2);
                }
            }
        }
        app.subscription_tab = SubscriptionTab::Repositories;
        app.show_disabled = true;
        assert_eq!(
            app.subscription_action_options()
                .last()
                .unwrap()
                .to_string(),
            "Hide disabled"
        );
    }

    #[test]
    fn chrome_buttons_target_their_widgets_without_dragging_on_every_inline_page() {
        use gh_ticker::window_layout::{COLLAPSED_HEIGHT, MIN_WIDTH};
        use iced::advanced::{Layout, Shell, layout, widget::Tree};
        assert_eq!(COLLAPSED_HEIGHT, 44.0);
        for page in [Page::Activity, Page::Subscriptions, Page::Settings] {
            for width in [MIN_WIDTH, 420.0, 840.0] {
                for (collapsed, settings) in [(false, false), (true, false), (false, true)] {
                    let mut app =
                        App::new(gh_ticker::preferences::Preferences::default(), None, None);
                    app.page = page;
                    app.preferences.collapsed = collapsed;
                    let size =
                        iced::Size::new(width, if collapsed { COLLAPSED_HEIGHT } else { 640.0 });
                    app.actual_size = size;
                    let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
                    let mut element = app.ticker_view();
                    let mut tree = Tree::new(&element);
                    let node = element.as_widget_mut().layout(
                        &mut tree,
                        &renderer,
                        &layout::Limits::new(size, size),
                    );
                    assert_eq!(node.size(), size);
                    let content = Layout::new(&node).children().next().unwrap();
                    let bounds = if !collapsed && !settings {
                        let drag_bar = content.children().next().unwrap();
                        let row = drag_bar.children().next().unwrap();
                        let bounds = row.children().nth(1).unwrap().bounds();
                        assert_eq!(
                            bounds,
                            iced::Rectangle::new(
                                Point::new(width - BAR_HEIGHT, 0.0),
                                iced::Size::new(BAR_HEIGHT, BAR_HEIGHT)
                            )
                        );
                        bounds
                    } else {
                        let body = content.children().nth(usize::from(!collapsed)).unwrap();
                        let inner = body.children().next().unwrap();
                        let footer = if collapsed {
                            inner
                        } else {
                            inner.children().last().unwrap()
                        };
                        assert_eq!(
                            footer.bounds().height,
                            if collapsed { BAR_HEIGHT } else { FOOTER_HEIGHT }
                        );
                        assert_eq!(
                            footer.bounds().y,
                            if collapsed {
                                OUTER_INSET
                            } else {
                                size.height - OUTER_INSET - FOOTER_HEIGHT
                            }
                        );
                        let footer_body = footer.children().last().unwrap();
                        let controls = footer_body.children().next().unwrap();
                        let buttons: Vec<_> = controls.children().collect();
                        if collapsed {
                            assert_eq!(
                                buttons.len(),
                                2,
                                "only status/drag and Expand; no Settings"
                            );
                            let expand = buttons.last().unwrap().bounds();
                            assert!(expand.width >= 16.0 && expand.height > 4.0);
                            assert_eq!(expand.x + expand.width, width - OUTER_INSET - FOOTER_INSET);
                            expand
                        } else {
                            let settings_bounds = buttons[buttons.len() - 2].bounds();
                            assert_eq!(settings_bounds.size(), iced::Size::new(26.0, 26.0));
                            assert_eq!(
                                settings_bounds.x + settings_bounds.width,
                                width - OUTER_INSET - FOOTER_INSET - GRIP_SIZE - 5.0
                            );
                            settings_bounds
                        }
                    };
                    assert!(bounds.x >= 0.0 && bounds.y >= 0.0);
                    assert!(bounds.x + bounds.width <= width);
                    assert!(bounds.y + bounds.height <= size.height);
                    // Cover the padding as well as the label/icon's center.
                    let mut messages = Vec::new();
                    for point in [
                        bounds.center(),
                        Point::new(bounds.x + 1.0, bounds.y + 1.0),
                        Point::new(
                            bounds.x + bounds.width - 1.0,
                            bounds.y + bounds.height - 1.0,
                        ),
                    ] {
                        messages.clear();
                        for event in [
                            mouse::Event::ButtonPressed(mouse::Button::Left),
                            mouse::Event::ButtonReleased(mouse::Button::Left),
                        ] {
                            element.as_widget_mut().update(
                                &mut tree,
                                &iced::Event::Mouse(event),
                                Layout::new(&node),
                                mouse::Cursor::Available(point),
                                &renderer,
                                &mut iced::advanced::clipboard::Null,
                                &mut Shell::new(&mut messages),
                                &iced::Rectangle::with_size(size),
                            );
                        }
                        assert!(
                            if settings {
                                matches!(messages.as_slice(), [Message::Settings])
                            } else {
                                matches!(messages.as_slice(), [Message::ToggleCollapsed])
                            },
                            "{page:?} {width} collapsed={collapsed} settings={settings} at {point:?}: {messages:?}"
                        );
                    }
                    drop(element);
                    let _ = app.update(messages.pop().unwrap());
                    assert_eq!(app.preferences.collapsed, !settings && !collapsed);
                    assert_eq!(app.page, if settings { Page::Settings } else { page });
                    assert_eq!(
                        app.target_size().height == COLLAPSED_HEIGHT,
                        !settings && !collapsed
                    );
                    assert!(app.controls_window_id().is_none());
                    assert!(app.debug_window_id().is_none());
                }
            }
        }
    }

    // Drive the production menu through the actual focus scope and action
    // wrappers, using CPU layout only (no native window or pointer overlay).
    fn menu_keys(app: &App, keys: &[(iced::keyboard::key::Named, bool)]) -> Vec<Message> {
        use iced::advanced::{Layout, Shell, layout, widget::Tree};
        use iced::keyboard::{
            Event, Key, Location, Modifiers,
            key::{NativeCode, Physical},
        };
        let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
        let mut element = subscription_control::focus_scope(app.subscription_actions());
        let mut tree = Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(iced::Size::ZERO, iced::Size::new(400.0, 2000.0)),
        );
        let mut messages = Vec::new();
        for &(named, shift) in keys {
            let key = Key::Named(named);
            let modifiers = if shift {
                Modifiers::SHIFT
            } else {
                Modifiers::empty()
            };
            let physical_key = Physical::Unidentified(NativeCode::Unidentified);
            for event in [
                Event::KeyPressed {
                    key: key.clone(),
                    modified_key: key.clone(),
                    physical_key,
                    location: Location::Standard,
                    modifiers,
                    text: None,
                    repeat: false,
                },
                Event::KeyReleased {
                    key: key.clone(),
                    modified_key: key,
                    physical_key,
                    location: Location::Standard,
                    modifiers,
                },
            ] {
                element.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Keyboard(event),
                    Layout::new(&node),
                    mouse::Cursor::Unavailable,
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &iced::Rectangle::with_size(node.size()),
                );
            }
        }
        messages
    }

    #[test]
    fn actions_trigger_and_every_choice_are_keyboard_reachable_in_both_directions() {
        use iced::keyboard::key::Named::{Enter, Space, Tab};
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        let _ = app.update(Message::Subscriptions);
        let before = app.preferences.github.clone();
        for activation in [Space, Enter] {
            let messages = menu_keys(&app, &[(Tab, false), (activation, false)]);
            assert!(matches!(
                messages.as_slice(),
                [Message::ToggleFilterActions]
            ));
            let _ = app.update(messages[0].clone());
            assert!(app.filter_actions_open);
            assert_eq!(app.preferences.github, before);
            for tab in [
                SubscriptionTab::Repositories,
                SubscriptionTab::Types,
                SubscriptionTab::People,
            ] {
                app.subscription_tab = tab;
                for (index, choice) in app.subscription_action_options().into_iter().enumerate() {
                    let mut keys = vec![(Tab, false); index + 2];
                    // Move off this choice, then Shift-Tab back before activation.
                    keys.extend([(Tab, false), (Tab, true), (activation, false)]);
                    let messages = menu_keys(&app, &keys);
                    assert!(
                        matches!(messages.as_slice(), [Message::FilterAction(selected)] if *selected == choice)
                    );
                }
            }
            let messages = menu_keys(&app, &[(Tab, false), (activation, false)]);
            assert!(matches!(
                messages.as_slice(),
                [Message::ToggleFilterActions]
            ));
            let _ = app.update(messages[0].clone());
            assert!(!app.filter_actions_open);
            assert_eq!(app.preferences.github, before);
        }
    }

    #[test]
    fn conditional_settings_rows_really_introduce_search_matches() {
        use iced::advanced::{
            Layout, layout,
            widget::{Id, Operation, Tree},
        };
        #[derive(Default)]
        struct Count(usize);
        impl Operation for Count {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn container(&mut self, id: Option<&Id>, _: iced::Rectangle) {
                self.0 += usize::from(id == Some(&Id::new("matching-setting")));
            }
        }
        fn matches(app: &App) -> usize {
            let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
            let mut element = app.application_settings();
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(iced::Size::ZERO, iced::Size::new(500.0, 2000.0)),
            );
            let mut count = Count::default();
            element
                .as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, &mut count);
            count.0
        }
        let mut app = App::new(
            gh_ticker::preferences::Preferences {
                live_github: false,
                ..Default::default()
            },
            None,
            None,
        );
        let _ = app.update(Message::Settings);
        let _ = app.update(Message::SettingsQuery("PushEvent".into()));
        assert_eq!(matches(&app), 0);
        let _ = app.update(Message::SoundMode(SoundMode::PerEventType));
        assert!(matches(&app) > 0);
        let _ = app.update(Message::SettingsQuery("Minimum interval".into()));
        assert_eq!(matches(&app), 0);
        let _ = app.update(Message::LiveGithub(true));
        assert!(matches(&app) > 0);
    }

    #[test]
    fn icon_help_names_the_next_display_action() {
        assert_eq!(display_action(false, false), "Show activity");
        assert_eq!(display_action(true, false), "Hide activity");
        assert_eq!(display_action(false, true), "Show activity");
    }

    #[test]
    fn watch_control_does_not_wrap_the_eye_in_a_second_tooltip() {
        for (watched, mixed) in [(false, false), (true, false), (false, true)] {
            assert!(
                watch_control(watched, mixed, true, Message::Debug)
                    .as_widget()
                    .tag()
                    == eye(watched, mixed, Message::Debug).as_widget().tag()
            );
        }
    }

    #[test]
    fn disabled_siblings_do_not_trap_owner_controls_in_show_or_watch_on() {
        // One enabled shown/watched child plus a disabled sibling: show toggles
        // to hide, and the eye toggles off, independent of the full row count.
        let state = OwnerToggleState::new(1, 1, 1);
        assert!(state.shown);
        assert!(!state.mixed);
        assert!(!state.watch_on);
        let state = OwnerToggleState::new(0, 1, 0);
        assert!(!state.shown);
        assert!(!state.mixed);
        assert!(state.watch_on);
        // A hidden unwatched sibling must not trap an otherwise mixed eye on.
        assert!(!OwnerToggleState::new(1, 2, 1).watch_on);
        assert!(!OwnerToggleState::new(0, 0, 0).shown);
    }

    #[test]
    fn repository_watch_edits_keep_expanded_owner_controls_in_place_until_collapse() {
        use iced::advanced::{
            Layout, layout,
            widget::{Id, Operation, Tree, operation::Focusable},
        };
        #[derive(Default)]
        struct Bounds(Vec<iced::Rectangle>);
        impl Operation for Bounds {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(
                &mut self,
                _: Option<&Id>,
                bounds: iced::Rectangle,
                _: &mut dyn Focusable,
            ) {
                self.0.push(bounds);
            }
        }
        fn bounds(app: &App) -> Vec<iced::Rectangle> {
            let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
            let mut view = app.subscription_filters();
            let mut tree = Tree::new(&view);
            let node = view.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(iced::Size::ZERO, iced::Size::new(700.0, 700.0)),
            );
            let mut bounds = Bounds::default();
            view.as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, &mut bounds);
            bounds.0
        }
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        app.page = super::super::Page::Subscriptions;
        app.subscription_tab = SubscriptionTab::Repositories;
        app.subscription_query.clear();
        app.data.events.clear();
        app.data.repositories = ["Alpha/a", "Beta/b"]
            .into_iter()
            .enumerate()
            .map(|(id, name)| Repository {
                id: id as u64 + 1,
                full_name: name.into(),
            })
            .collect();
        app.preferences.expanded_owners = ["alpha".to_owned()].into_iter().collect();
        app.preferences.github.set_repository_watched(1, true);
        app.preferences.github.set_repository_watched(2, false);
        let before = bounds(&app);
        for watched in [false, true, false] {
            let _ = app.update(Message::RepositoryWatch(1, watched));
            assert_eq!(
                app.preferences.github.repository_watched(1, "Alpha/a"),
                watched
            );
            assert_eq!(bounds(&app), before, "watch edits must not move controls");
        }
        assert_eq!(app.filter_watch_positions.get("alpha"), Some(&true));
        let stats = owner_stats(
            &app.data.repositories,
            &app.preferences.github,
            &BTreeMap::new(),
        );
        let [watched, _] = filter_owner_groups(
            &app.data.repositories,
            "",
            &stats,
            Some(&app.filter_watch_positions),
        );
        assert_eq!(watched[0].key, "alpha");
        let _ = app.update(Message::ExpandOwner("alpha".into()));
        assert!(app.filter_watch_positions.is_empty());
        let [watched, _] = filter_owner_groups(
            &app.data.repositories,
            "",
            &stats,
            Some(&app.filter_watch_positions),
        );
        assert!(watched.is_empty(), "collapse applies the new grouping");
        let _ = app.update(Message::ExpandOwner("alpha".into()));
        let before = bounds(&app);
        let _ = app.update(Message::RepositoryWatch(1, true));
        assert_eq!(
            bounds(&app),
            before,
            "watching from the Unwatched section is stable too"
        );
        assert_eq!(app.filter_watch_positions.get("alpha"), Some(&false));
        let _ = app.select_page(super::super::Page::Activity);
        assert!(
            app.filter_watch_positions.is_empty(),
            "reopening Filters regroups live state"
        );
    }

    #[test]
    fn root_filter_pointer_targets_separate_display_expansion_and_watch_after_reordering() {
        use iced::advanced::{
            Layout, Shell, layout,
            widget::{Id, Operation, Tree, operation::Focusable},
        };
        #[derive(Default)]
        struct Bounds(Vec<iced::Rectangle>);
        impl Operation for Bounds {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(&mut self, _: Option<&Id>, rect: iced::Rectangle, _: &mut dyn Focusable) {
                self.0.push(rect);
            }
        }
        fn click(app: &App, tree: &mut Tree, row: usize, control: usize, padding: bool) -> Message {
            let size = iced::Size::new(700.0, 900.0);
            let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
            let mut view = app.view(app.window.unwrap());
            tree.diff(&view);
            let node =
                view.as_widget_mut()
                    .layout(tree, &renderer, &layout::Limits::new(size, size));
            let mut bounds = Bounds::default();
            view.as_widget_mut()
                .operate(tree, Layout::new(&node), &renderer, &mut bounds);
            // Each tree row has three focusable controls on one baseline, with
            // a Fill sibling and the eye beyond the non-focusable count column.
            let rows: Vec<_> = bounds
                .0
                .windows(3)
                .filter(|b| {
                    (b[0].center_y() - b[1].center_y()).abs() < 0.01
                        && (b[1].center_y() - b[2].center_y()).abs() < 0.01
                        && (b[0].width > 150.0 || b[1].width > 150.0)
                        && b[2].width < 50.0
                        && b[2].x - (b[1].x + b[1].width) > COUNT_WIDTH
                })
                .collect();
            let controls = rows.get(row).expect("visible owner/repository row");
            assert!(
                controls[0].width < 50.0,
                "display must be a standalone icon"
            );
            assert!(
                controls[1].width > 150.0,
                "expansion name must fill row padding"
            );
            let rect = controls[control];
            let point = if padding {
                Point::new(rect.x + rect.width - 2.0, rect.y + 2.0)
            } else {
                rect.center()
            };
            let mut messages = Vec::new();
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                view.as_widget_mut().update(
                    tree,
                    &iced::Event::Mouse(event),
                    Layout::new(&node),
                    mouse::Cursor::Available(point),
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &iced::Rectangle::with_size(size),
                );
            }
            assert_eq!(
                messages.len(),
                1,
                "one target per click: row={row} control={control} point={point:?}: {messages:?}"
            );
            messages.pop().unwrap()
        }
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        app.window = Some(iced::window::Id::unique());
        app.page = Page::Subscriptions;
        app.subscription_tab = SubscriptionTab::Repositories;
        app.preferences.expanded_owners.clear();
        app.preferences.expanded_repositories.clear();
        app.data.events.clear();
        app.data.repositories = ["Alpha/a", "Alpha/b", "Beta/c"]
            .into_iter()
            .enumerate()
            .map(|(id, name)| Repository {
                id: id as u64 + 1,
                full_name: name.into(),
            })
            .collect();
        for id in 1..=3 {
            app.preferences.github.set_repository_watched(id, true);
        }
        let mut tree = Tree::new(app.view(app.window.unwrap()));
        for padding in [false, true] {
            let message = click(&app, &mut tree, 0, 1, padding);
            assert!(
                matches!(&message, Message::ExpandOwner(key) if key == "alpha"),
                "{message:?}"
            );
            let _ = app.update(message);
            assert_eq!(app.preferences.expanded_owners.contains("alpha"), !padding);
        }
        let message = click(&app, &mut tree, 0, 0, false);
        assert!(matches!(&message, Message::Owner(key, false) if key == "alpha"));
        let _ = app.update(message);
        assert!(app.preferences.expanded_owners.is_empty());
        // Hiding Alpha moves it after shown Beta even before watch changes.
        let message = click(&app, &mut tree, 1, 2, false);
        assert!(matches!(&message, Message::OwnerWatch(key, false) if key == "alpha"));
        let _ = app.update(message);
        assert!(app.preferences.expanded_owners.is_empty());
        // Alpha now follows watched Beta. Reuse the original root Tree.
        let message = click(&app, &mut tree, 1, 1, true);
        assert!(matches!(&message, Message::ExpandOwner(key) if key == "alpha"));
        let _ = app.update(message);
        let message = click(&app, &mut tree, 2, 1, true);
        assert!(matches!(message, Message::ExpandRepository(1)));
        let _ = app.update(message);
        assert!(app.preferences.expanded_repositories.contains(&1));
        let message = click(&app, &mut tree, 2, 0, false);
        assert!(matches!(message, Message::Repository(1, true)));
        let _ = app.update(message);
        assert!(app.preferences.expanded_repositories.contains(&1));
        // Existing show behavior also watches a, moving Alpha back ahead of
        // Beta. The independent eye must not change its display selection.
        let message = click(&app, &mut tree, 1, 2, false);
        assert!(matches!(message, Message::RepositoryWatch(1, false)));
        let _ = app.update(message);
        assert!(app.preferences.expanded_repositories.contains(&1));
        assert!(app.preferences.github.repository_allowed(1, "Alpha/a"));
        let message = click(&app, &mut tree, 1, 1, false);
        assert!(matches!(message, Message::ExpandRepository(1)));
        let _ = app.update(message);
        assert!(!app.preferences.expanded_repositories.contains(&1));
        let message = click(&app, &mut tree, 2, 0, false);
        assert!(matches!(message, Message::Repository(2, true)));
        let _ = app.update(message);
        let message = click(&app, &mut tree, 1, 0, false);
        assert!(matches!(message, Message::Repository(1, false)));
        let _ = app.update(message);
        // Shown b now precedes hidden a. Its original Tree still targets a.
        let message = click(&app, &mut tree, 2, 1, true);
        assert!(matches!(message, Message::ExpandRepository(1)));
        let _ = app.update(message);
        assert!(app.preferences.expanded_repositories.contains(&1));
    }

    #[test]
    fn filter_reordering_keeps_keyboard_focus_on_the_same_owner_or_repository() {
        use iced::advanced::{
            Layout, layout,
            widget::{Id, Operation, Tree, operation::Focusable},
        };
        struct Focus {
            target: Option<usize>,
            index: usize,
            focused: Option<usize>,
        }
        impl Operation for Focus {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(&mut self, _: Option<&Id>, _: iced::Rectangle, state: &mut dyn Focusable) {
                if let Some(target) = self.target {
                    if target == self.index {
                        state.focus();
                    } else {
                        state.unfocus();
                    }
                }
                if state.is_focused() {
                    self.focused = Some(self.index);
                }
                self.index += 1;
            }
        }
        for child in [false, true] {
            let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
            app.subscription_tab = SubscriptionTab::Repositories;
            app.subscription_query.clear();
            app.preferences.expanded_owners.clear();
            app.preferences.expanded_repositories.clear();
            app.data.events.clear();
            app.data.repositories = if child {
                ["Alpha/a", "Alpha/b"]
            } else {
                ["Alpha/a", "Beta/b"]
            }
            .into_iter()
            .enumerate()
            .map(|(id, name)| Repository {
                id: id as u64 + 1,
                full_name: name.into(),
            })
            .collect();
            for id in [1, 2] {
                app.preferences.github.set_repository_watched(id, true);
            }
            if child {
                app.preferences.expanded_owners.insert("alpha".into());
            }
            let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
            let limits = layout::Limits::new(iced::Size::ZERO, iced::Size::new(700.0, 700.0));
            let target = if child { 4 } else { 3 }; // First repo check or first owner eye.
            let mut tree;
            {
                let mut element = app.subscription_filters();
                tree = Tree::new(&element);
                let node = element
                    .as_widget_mut()
                    .layout(&mut tree, &renderer, &limits);
                let mut focus = Focus {
                    target: Some(target),
                    index: 0,
                    focused: None,
                };
                element.as_widget_mut().operate(
                    &mut tree,
                    Layout::new(&node),
                    &renderer,
                    &mut focus,
                );
                assert_eq!(focus.focused, Some(target));
            }
            if child {
                app.preferences.github.set_repository(1, false);
            } else {
                app.preferences.github.set_repository_watched(1, false);
            }
            let mut element = app.subscription_filters();
            tree.diff(&element);
            let node = element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &limits);
            let mut focus = Focus {
                target: None,
                index: 0,
                focused: None,
            };
            element
                .as_widget_mut()
                .operate(&mut tree, Layout::new(&node), &renderer, &mut focus);
            assert_eq!(
                focus.focused,
                Some(if child { 7 } else { 6 }),
                "focus must move with the original row, not remain at its old index"
            );
        }
    }

    #[test]
    fn filter_sections_keep_watched_children_under_their_owner_and_checked_rows_first() {
        let repositories: Vec<_> = [
            "Zulu/one",
            "Alpha/shown-unwatched",
            "Alpha/hidden-watched",
            "Beta/one",
            "Hidden/one",
            "Disabled/one",
        ]
        .into_iter()
        .enumerate()
        .map(|(id, name)| Repository {
            id: id as u64 + 1,
            full_name: name.into(),
        })
        .collect();
        let mut filters = Filters::default();
        filters.set_owner_watched("alpha", false);
        filters.set_repository(3, false);
        filters.set_repository_watched(3, true);
        filters.set_repository_watched(4, false);
        filters.set_repository(5, false);
        filters.set_repository_watched(5, true);
        filters.set_repository_participating(6, false);
        let stats = owner_stats(&repositories, &filters, &BTreeMap::new());
        let [watched, unwatched] = filter_owner_groups(&repositories, "", &stats, None);
        assert_eq!(
            watched.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["alpha", "zulu", "hidden"]
        );
        assert_eq!(
            unwatched.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["beta", "disabled"]
        );
        assert!(!filters.owner_watched("alpha"));
        let alpha = &watched[0];
        let [shown, hidden] = filter_repository_groups(alpha.matching.iter().copied(), &filters);
        assert_eq!(shown.iter().map(|r| r.id).collect::<Vec<_>>(), [2]);
        assert_eq!(hidden.iter().map(|r| r.id).collect::<Vec<_>>(), [3]);
        assert!(!filters.repository_watched(shown[0].id, &shown[0].full_name));
        assert!(filters.repository_watched(hidden[0].id, &hidden[0].full_name));
        // Every repository occurs once, inside its original owner.
        let mut ids = watched
            .iter()
            .chain(&unwatched)
            .flat_map(|owner| {
                owner.matching.iter().map(|repo| {
                    assert_eq!(repo.owner().to_ascii_lowercase(), owner.key);
                    repo.id
                })
            })
            .collect::<Vec<_>>();
        ids.sort_unstable();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
        // A search matching only the unwatched child must not move the owner down.
        let [watched, unwatched] =
            filter_owner_groups(&repositories, "shown-unwatched", &stats, None);
        assert!(unwatched.is_empty());
        assert_eq!(watched.len(), 1);
        assert_eq!(watched[0].key, "alpha");
        assert_eq!(watched[0].matching[0].id, 2);
        assert_eq!(watched[0].repositories.len(), 2);
        // Hiding disabled rows changes visibility, not the grouping basis.
        let visible = repositories
            .iter()
            .filter(|r| filters.repository_participating(r.id, &r.full_name))
            .cloned()
            .collect::<Vec<_>>();
        let [watched, unwatched] = filter_owner_groups(&visible, "", &stats, None);
        assert_eq!(
            watched.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["alpha", "zulu", "hidden"]
        );
        assert_eq!(
            unwatched.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["beta"]
        );
        let [watched, unwatched] = filter_owner_groups(&repositories, "no-match", &stats, None);
        assert!(watched.is_empty() && unwatched.is_empty());
    }

    #[test]
    fn owner_stats_preserve_full_catalog_counts_and_mixed_states() {
        let repositories: Vec<_> = [
            "Acme/one",
            "ACME/hidden",
            "acme/disabled",
            "Acme/unwatched",
            "Beta/one",
            "BETA/hidden",
            "Disabled/one",
        ]
        .into_iter()
        .enumerate()
        .map(|(id, name)| Repository {
            id: id as u64 + 1,
            full_name: name.into(),
        })
        .collect();
        let mut filters = Filters::default();
        filters.set_repository(2, false);
        filters.set_repository_watched(2, true);
        filters.set_repository_participating(3, false);
        filters.set_repository_watched(4, false);
        filters.set_repository(6, false);
        filters.set_repository_watched(6, false);
        filters.set_owner_participating("DISABLED", false);
        let counts = BTreeMap::from([
            (1, BTreeMap::from([("PushEvent", 2), ("IssuesEvent", 3)])),
            (2, BTreeMap::from([("PushEvent", 7)])),
            (3, BTreeMap::from([("PushEvent", 11)])),
            (5, BTreeMap::from([("PushEvent", 13)])),
            (7, BTreeMap::from([("PushEvent", 17)])),
        ]);
        let stats = owner_stats(&repositories, &filters, &counts);
        assert_eq!(stats.len(), 3);
        assert_eq!(
            stats["acme"],
            OwnerStats {
                total: 4,
                selected: 2,
                watched: 2,
                eligible: 3,
                count: 23,
            }
        );
        assert_eq!(
            stats["beta"],
            OwnerStats {
                total: 2,
                selected: 1,
                watched: 1,
                eligible: 2,
                count: 13,
            }
        );
        assert_eq!(
            stats["disabled"],
            OwnerStats {
                total: 1,
                selected: 0,
                watched: 0,
                eligible: 0,
                count: 17,
            }
        );
        let acme = &stats["acme"];
        let toggle = OwnerToggleState::new(acme.selected, acme.eligible, acme.watched);
        assert!(toggle.mixed);
        assert!(!toggle.shown);
        assert!(!toggle.watch_on);
        assert!(acme.watched > 0 && acme.watched < acme.total);
    }

    #[test]
    fn filtered_collapsed_owner_rows_keep_full_catalog_state_and_repository_action_scope() {
        use iced::advanced::widget::Tree;
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        app.data.repositories = ["Acme/needle", "ACME/hidden", "acme/disabled", "Other/one"]
            .into_iter()
            .enumerate()
            .map(|(id, name)| Repository {
                id: id as u64 + 1,
                full_name: name.into(),
            })
            .collect();
        app.data.events.clear();
        app.preferences.github.set_repository(2, false);
        app.preferences
            .github
            .set_repository_participating(3, false);
        app.subscription_query = "aCmE/needle".into();
        app.preferences.expanded_owners.clear();
        let counts = BTreeMap::from([(3, BTreeMap::from([("PushEvent", 9)]))]);
        let expected = OwnerStats {
            total: 3,
            selected: 1,
            watched: 2,
            eligible: 2,
            count: 9,
        };
        for show_disabled in [false, true] {
            app.show_disabled = show_disabled;
            let catalog: Vec<_> = app
                .data
                .repositories
                .iter()
                .filter(|repo| {
                    show_disabled
                        || app
                            .preferences
                            .github
                            .repository_participating(repo.id, &repo.full_name)
                })
                .cloned()
                .collect();
            let mut owners = group_repositories(&catalog, &app.subscription_query);
            assert_eq!(owners.len(), 1);
            let owner = owners.remove(0);
            assert_eq!(owner.key, "acme");
            assert_eq!(
                owner
                    .matching
                    .iter()
                    .map(|repo| repo.id)
                    .collect::<Vec<_>>(),
                [1]
            );
            let stats = owner_stats(&app.data.repositories, &app.preferences.github, &counts);
            assert_eq!(stats[&owner.key], expected);
            let toggle =
                OwnerToggleState::new(expected.selected, expected.eligible, expected.watched);
            assert!(toggle.mixed);
            assert!(!app.preferences.expanded_owners.contains(&owner.key));
            let _ = Tree::new(app.owner_tree_row(owner, &stats["acme"], &[], &counts));
            let before = app.preferences.clone();
            let _ = Tree::new(app.subscription_filters());
            assert_eq!(app.preferences, before);
        }
        // A repository-name search still targets only that repository, not its owner.
        let _ = app.update(Message::FilterAction(FilterAction::Unwatch(true)));
        assert!(!app.preferences.github.repository_watched(1, "Acme/needle"));
        assert!(app.preferences.github.repository_watched(4, "Other/one"));
        app.preferences.github.set_repository(2, true);
        assert!(app.preferences.github.repository_watched(2, "ACME/hidden"));
    }

    #[test]
    fn owner_stats_visit_ten_thousand_repositories_once_for_a_thousand_owners() {
        let repositories: Vec<_> = (0..10_000)
            .map(|id| Repository {
                id,
                full_name: format!(
                    "{}{}/repo{id}",
                    if id % 2 == 0 { "OWNER" } else { "owner" },
                    id / 10
                ),
            })
            .collect();
        let filters = Filters::default();
        let counts = BTreeMap::from([(9_999, BTreeMap::from([("PushEvent", 3)]))]);
        let mut visits = 0;
        let stats = owner_stats(
            repositories.iter().inspect(|_| visits += 1),
            &filters,
            &counts,
        );
        assert_eq!(visits, 10_000);
        assert_eq!(stats.len(), 1_000);
        // Every collapsed row consumes a lookup, not another catalog traversal.
        for owner in group_repositories(&repositories, "") {
            let stats = &stats[&owner.key];
            assert_eq!(
                (stats.total, stats.selected, stats.watched, stats.eligible),
                (10, 10, 10, 10)
            );
            assert_eq!(stats.count, if owner.key == "owner999" { 3 } else { 0 });
        }
        assert_eq!(visits, 10_000);
    }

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
    fn settings_search_never_removes_controls_in_either_sound_mode() {
        use iced::advanced::widget::Tree;
        fn shape(tree: &Tree) -> Vec<usize> {
            let mut result = vec![tree.children.len()];
            for child in &tree.children {
                result.extend(shape(child));
            }
            result
        }
        let mut app = App::new(
            gh_ticker::preferences::Preferences {
                live_github: false,
                ..Default::default()
            },
            None,
            None,
        );
        // Exercise per-type sound rows from the mock feed as well as polling.
        app.preferences.live_github = true;
        app.page = Page::Settings;
        for mode in [SoundMode::AllEvents, SoundMode::PerEventType] {
            app.preferences.sounds.mode = mode;
            let before = app.preferences.clone();
            app.settings_query.clear();
            let baseline = shape(&Tree::new(app.application_settings()));
            for query in ["sound", "interval", "debug", "no-such-setting", ""] {
                app.settings_query = query.to_owned();
                assert_eq!(shape(&Tree::new(app.application_settings())), baseline);
                assert_eq!(app.preferences, before);
            }
        }
    }

    #[test]
    fn discovery_notice_is_in_measured_activity_header_only_and_grows_when_wrapped() {
        use iced::advanced::{layout, widget::Tree};
        fn header_height(app: &App, width: f32) -> f32 {
            // CPU text/layout only: no window, event loop, GPU or native UI.
            let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
            let mut element = app.context_header();
            let mut tree = Tree::new(&element);
            element
                .as_widget_mut()
                .layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(iced::Size::ZERO, iced::Size::new(width, 2000.0)),
                )
                .size()
                .height
        }
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        let base = header_height(&app, 400.0);
        app.discovery_notices.observe(&[], &app.preferences.github);
        app.data.repositories.push(Repository {
            id: 1,
            full_name: format!("long-owner/{}", "long-repository-name-".repeat(8)),
        });
        app.discovery_notices
            .observe(&app.data.repositories, &app.preferences.github);
        let expanded = header_height(&app, 400.0);
        assert!(expanded > base);
        assert!(header_height(&app, 200.0) > expanded);
        // Measured toolbar geometry is the existing fit input, not a footer budget.
        let _ = app.update(Message::Measured(
            Surface::Stream,
            ContentPart::Toolbar,
            iced::Size::new(400.0, expanded),
        ));
        for page in [Page::Subscriptions, Page::Settings] {
            app.page = page;
            let with_pending = header_height(&app, 400.0);
            app.discovery_notices.dismiss(1);
            assert_eq!(header_height(&app, 400.0), with_pending);
            // Queue again for the other page with a genuinely new stable ID.
            app.data.repositories[0].id += 1;
            app.discovery_notices
                .observe(&app.data.repositories, &app.preferences.github);
        }
        app.page = Page::Activity;
        let id = app.data.repositories[0].id;
        let _ = app.update(Message::DismissDiscovery(id));
        assert_eq!(header_height(&app, 400.0), base);
    }

    #[test]
    fn age_toggle_is_right_aligned_below_search_and_clickable_in_both_states() {
        use iced::advanced::{
            Layout, Shell, layout,
            widget::{Id, Operation, Tree, operation::Focusable},
        };
        #[derive(Default)]
        struct Bounds(Vec<iced::Rectangle>);
        impl Operation for Bounds {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(
                &mut self,
                _: Option<&Id>,
                bounds: iced::Rectangle,
                _: &mut dyn Focusable,
            ) {
                self.0.push(bounds);
            }
        }
        for width in [gh_ticker::window_layout::MIN_WIDTH, 420.0, 840.0] {
            for show_all in [false, true] {
                let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
                app.show_all_events = show_all;
                let renderer = iced::Renderer::new(iced::Font::default(), iced::Pixels(16.0));
                let mut element = app.context_header();
                let mut tree = Tree::new(&element);
                let size = iced::Size::new(width, 2000.0);
                let node = element.as_widget_mut().layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(iced::Size::ZERO, size),
                );
                let mut bounds = Bounds::default();
                element.as_widget_mut().operate(
                    &mut tree,
                    Layout::new(&node),
                    &renderer,
                    &mut bounds,
                );
                let search = bounds.0.first().unwrap();
                let toggle = bounds.0.last().unwrap();
                assert!(toggle.y >= search.y + search.height);
                assert_eq!(toggle.x + toggle.width, width - 10.0);
                assert!(toggle.width > 30.0 && toggle.height > 10.0);
                for (point, hit) in [
                    (toggle.center(), true),
                    (Point::new(toggle.x + 1.0, toggle.y + 1.0), true),
                    (
                        Point::new(
                            toggle.x + toggle.width - 1.0,
                            toggle.y + toggle.height - 1.0,
                        ),
                        true,
                    ),
                    (Point::new(toggle.x - 2.0, toggle.center().y), false),
                ] {
                    let mut messages = Vec::new();
                    for event in [
                        mouse::Event::ButtonPressed(mouse::Button::Left),
                        mouse::Event::ButtonReleased(mouse::Button::Left),
                    ] {
                        element.as_widget_mut().update(
                            &mut tree,
                            &iced::Event::Mouse(event),
                            Layout::new(&node),
                            mouse::Cursor::Available(point),
                            &renderer,
                            &mut iced::advanced::clipboard::Null,
                            &mut Shell::new(&mut messages),
                            &iced::Rectangle::with_size(size),
                        );
                    }
                    if hit {
                        assert!(matches!(messages.as_slice(), [Message::ToggleOlderEvents]));
                    } else {
                        assert!(messages.is_empty(), "blank space is not a toggle target");
                    }
                }
            }
        }
    }

    #[test]
    fn exactly_one_context_search_in_every_main_header() {
        use iced::advanced::widget::Tree;
        let input: Element<'_, Message> = text_input("", "").into();
        let tag = Tree::new(&input).tag;
        fn count(tree: &Tree, tag: iced::advanced::widget::tree::Tag) -> usize {
            usize::from(tree.tag == tag)
                + tree
                    .children
                    .iter()
                    .map(|child| count(child, tag))
                    .sum::<usize>()
        }
        let mut app = App::new(gh_ticker::preferences::Preferences::default(), None, None);
        for page in [Page::Activity, Page::Subscriptions, Page::Settings] {
            app.page = page;
            for tab in [
                SubscriptionTab::Repositories,
                SubscriptionTab::Types,
                SubscriptionTab::People,
            ] {
                app.subscription_tab = tab;
                assert_eq!(count(&Tree::new(app.context_header()), tag), 1);
            }
        }
    }

    #[test]
    fn selected_tab_stays_highlighted_without_hover() {
        let selected = tab_style(true, button::Status::Active);
        assert!(selected.background.is_some());
        assert_eq!(selected.text_color, BLUE);
    }
}
