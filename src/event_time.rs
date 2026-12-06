use chrono::{DateTime, TimeZone, Timelike};

/// Compare instants, not RFC3339 spellings (offsets and precision can differ).
/// Invalid timestamps sort before valid ones, deterministically by raw text.
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    match (
        DateTime::parse_from_rfc3339(a),
        DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        (Ok(_), Err(_)) => std::cmp::Ordering::Greater,
        (Err(_), Ok(_)) => std::cmp::Ordering::Less,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

pub fn tooltip(
    activity: &crate::sources::github::ActivityRecord,
    origin: crate::sources::github::EventOrigin,
) -> String {
    if let Some(occurred) = activity.occurred_at() {
        format!(
            "Occurred {occurred} · {}; event time, not poll time",
            origin.label()
        )
    } else {
        let mut label = format!(
            "Observed {} · {}; observation time, not occurrence time",
            activity.sort_at(),
            origin.label()
        );
        if let Some(updated) = activity.source_updated_at() {
            label.push_str(&format!(
                " · Source updated {updated} (not occurrence time)"
            ));
        }
        label
    }
}

pub fn label<Tz: TimeZone>(timestamp: &str, now: &DateTime<Tz>) -> String {
    let Ok(event) = DateTime::parse_from_rfc3339(timestamp) else {
        return "Unknown time".to_owned();
    };
    let event = event.with_timezone(&now.timezone());
    let days = now
        .date_naive()
        .signed_duration_since(event.date_naive())
        .num_days();
    match days {
        1 => "yesterday".to_owned(),
        2.. => format!("{days} days ago"),
        _ => {
            let (is_pm, hour) = event.hour12();
            let period = if is_pm { "PM" } else { "AM" };
            format!("{hour}:{:02} {period}", event.minute())
        }
    }
}

/// Row metadata includes seconds, so events in the same polling batch are
/// distinguishable without hovering. Callers label observation vs occurrence.
pub fn detail_label<Tz: TimeZone>(timestamp: &str, now: &DateTime<Tz>) -> String {
    let Ok(event) = DateTime::parse_from_rfc3339(timestamp) else {
        return "Unknown time".to_owned();
    };
    let event = event.with_timezone(&now.timezone());
    let days = now
        .date_naive()
        .signed_duration_since(event.date_naive())
        .num_days();
    let (is_pm, hour) = event.hour12();
    let clock = format!(
        "{hour}:{:02}:{:02} {}",
        event.minute(),
        event.second(),
        if is_pm { "PM" } else { "AM" }
    );
    match days {
        1 => format!("Yesterday · {clock}"),
        2.. => format!("{days}d ago · {clock}"),
        _ => clock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_details_show_seconds_and_keep_day_context() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T16:00:00+00:00").unwrap();
        assert_eq!(detail_label("2026-04-10T15:04:17Z", &now), "3:04:17 PM");
        assert_eq!(
            detail_label("2026-04-09T15:04:18Z", &now),
            "Yesterday · 3:04:18 PM"
        );
        assert_eq!(
            detail_label("2026-04-08T15:04:19Z", &now),
            "2d ago · 3:04:19 PM"
        );
        assert_eq!(detail_label("bad", &now), "Unknown time");
        let local = DateTime::parse_from_rfc3339("2026-04-10T00:30:00-07:00").unwrap();
        assert_eq!(
            detail_label("2026-04-10T06:45:21Z", &local),
            "Yesterday · 11:45:21 PM"
        );
    }

    #[test]
    fn today_uses_twelve_hour_clock() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T16:00:00+00:00").unwrap();
        for (timestamp, expected) in [
            ("2026-04-10T00:00:00Z", "12:00 AM"),
            ("2026-04-10T12:00:00Z", "12:00 PM"),
            ("2026-04-10T15:04:00Z", "3:04 PM"),
        ] {
            assert_eq!(label(timestamp, &now), expected);
        }
    }

    #[test]
    fn past_dates_use_calendar_days() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T00:05:00+00:00").unwrap();
        assert_eq!(label("2026-04-09T23:55:00Z", &now), "yesterday");
        assert_eq!(label("2026-04-08T23:55:00Z", &now), "2 days ago");
        assert_eq!(label("2026-04-01T00:00:00Z", &now), "9 days ago");
    }

    #[test]
    fn event_is_converted_to_now_timezone() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T00:30:00-07:00").unwrap();
        assert_eq!(label("2026-04-10T06:45:00Z", &now), "yesterday");
        assert_eq!(label("2026-04-10T07:04:00Z", &now), "12:04 AM");
    }

    #[test]
    fn offset_changes_do_not_turn_calendar_days_into_elapsed_days() {
        let now = DateTime::parse_from_rfc3339("2026-03-09T00:15:00-04:00").unwrap();
        assert_eq!(label("2026-03-07T23:30:00-05:00", &now), "yesterday");
        let now = DateTime::parse_from_rfc3339("2026-11-02T01:15:00-05:00").unwrap();
        assert_eq!(label("2026-11-01T01:30:00-04:00", &now), "yesterday");
    }

    #[test]
    fn future_dates_use_local_clock() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T00:00:00-07:00").unwrap();
        assert_eq!(label("2026-04-12T22:04:00Z", &now), "3:04 PM");
    }

    #[test]
    fn malformed_timestamp_is_unknown() {
        let now = DateTime::parse_from_rfc3339("2026-04-10T00:00:00Z").unwrap();
        for timestamp in ["", "not a timestamp", "2026-02-30T12:00:00Z"] {
            assert_eq!(label(timestamp, &now), "Unknown time");
        }
    }
}
