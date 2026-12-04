use gh_ticker::window_layout::{
    BAR_HEIGHT, ContentPart, LayoutMeasurements, MIN_WIDTH, Surface, WindowPreferences,
};

#[test]
fn auto_size_follows_measured_content_but_caps_long_feeds() {
    let mut layout = LayoutMeasurements::default();
    let preferences = WindowPreferences::default();
    layout.record(Surface::Stream, ContentPart::Toolbar, 50.0);
    layout.record(Surface::Stream, ContentPart::Body, 40.0);
    let compact = layout.size(Surface::Stream, &preferences, false, None);
    assert!(compact[1] < 200.0);
    layout.record(Surface::Stream, ContentPart::Body, 10_000.0);
    assert_eq!(
        layout.size(Surface::Stream, &preferences, false, None)[1],
        640.0
    );
}

#[test]
fn manual_size_wins_until_fit_is_requested_and_width_is_kept() {
    let layout = LayoutMeasurements::default();
    let mut preferences = WindowPreferences {
        width: 600.0,
        height: Some(350.0),
    };
    assert_eq!(
        layout.size(Surface::Stream, &preferences, false, None),
        [600.0, 350.0]
    );
    preferences.height = None;
    assert_eq!(
        layout.size(Surface::Stream, &preferences, false, None)[0],
        600.0
    );
    assert_eq!(
        layout.size(Surface::Stream, &preferences, true, None)[1],
        BAR_HEIGHT
    );
    assert_eq!(preferences.height, None);
}

#[test]
fn settings_measurements_are_separate_and_growth_is_screen_bounded() {
    let mut layout = LayoutMeasurements::default();
    for (part, height) in [
        (ContentPart::SettingsHeader, 60.0),
        (ContentPart::Toolbar, 40.0),
        (ContentPart::Body, 1000.0),
        (ContentPart::Note, 20.0),
    ] {
        layout.record(Surface::Repositories, part, height);
    }
    let size = layout.size(
        Surface::Repositories,
        &WindowPreferences::default(),
        false,
        Some(600.0),
    );
    assert!(size[1] <= 510.0);
    assert_ne!(
        size,
        layout.size(Surface::Stream, &WindowPreferences::default(), false, None)
    );
}

#[test]
fn invalid_measurements_and_saved_sizes_do_not_panic() {
    let mut layout = LayoutMeasurements::default();
    assert!(!layout.record(Surface::Stream, ContentPart::Body, f32::NAN));
    let size = layout.size(
        Surface::Stream,
        &WindowPreferences {
            width: f32::NAN,
            height: Some(-1.0),
        },
        false,
        None,
    );
    assert!(size[0] >= MIN_WIDTH);
    assert!(size[1] > BAR_HEIGHT);
}
