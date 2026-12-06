use gh_ticker::window_layout::{
    BAR_HEIGHT, COLLAPSED_HEIGHT, CONFIG_INSET_HEIGHT, ContentPart, FOOTER_HEIGHT,
    LayoutMeasurements, MIN_WIDTH, OUTER_INSET, STREAM_INSET_HEIGHT, Surface, WindowPreferences,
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
fn stream_auto_fit_excludes_top_inset_but_collapsed_height_is_unchanged() {
    let mut layout = LayoutMeasurements::default();
    layout.record(Surface::Stream, ContentPart::Toolbar, 50.0);
    layout.record(Surface::Stream, ContentPart::Body, 100.0);
    assert_eq!(
        layout.size(Surface::Stream, &WindowPreferences::default(), false, None)[1],
        50.0 + 100.0 + BAR_HEIGHT + FOOTER_HEIGHT + STREAM_INSET_HEIGHT
    );
    assert_eq!(STREAM_INSET_HEIGHT, 8.0);
    assert_eq!(COLLAPSED_HEIGHT, BAR_HEIGHT + 2.0 * OUTER_INSET);
    assert_eq!(COLLAPSED_HEIGHT, 44.0);
}

#[test]
fn configuration_auto_fit_keeps_both_outer_insets() {
    let mut layout = LayoutMeasurements::default();
    layout.record(Surface::Settings, ContentPart::SettingsHeader, 60.0);
    layout.record(Surface::Settings, ContentPart::Body, 200.0);
    assert_eq!(CONFIG_INSET_HEIGHT, 16.0);
    assert_eq!(
        layout.size(
            Surface::Settings,
            &WindowPreferences::default(),
            false,
            None
        )[1],
        60.0 + 200.0 + BAR_HEIGHT + FOOTER_HEIGHT + CONFIG_INSET_HEIGHT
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
        COLLAPSED_HEIGHT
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

#[test]
fn configuration_defaults_to_840_by_640_and_keeps_manual_sizes() {
    use gh_ticker::window_layout::configuration_size;
    assert_eq!(
        configuration_size(&WindowPreferences::default(), None),
        [840.0, 640.0]
    );
    let saved = WindowPreferences {
        width: 960.0,
        height: Some(710.0),
    };
    assert_eq!(configuration_size(&saved, None), [960.0, 710.0]);
    assert_eq!(
        configuration_size(&saved, Some([800.0, 600.0])),
        [800.0, 600.0]
    );
    assert_eq!(saved.width, 960.0);
    assert_eq!(saved.height, Some(710.0));
}

#[test]
fn configuration_clamps_both_axes_even_below_usual_minimums() {
    use gh_ticker::window_layout::{clamp_to_monitor, configuration_size};
    for screen in [[300.0, 180.0], [100.0, 30.0], [720.0, 450.0]] {
        assert_eq!(
            configuration_size(&WindowPreferences::default(), Some(screen)),
            screen
        );
        let collapsed = clamp_to_monitor([840.0, COLLAPSED_HEIGHT], Some(screen));
        assert!(collapsed[0] <= screen[0] && collapsed[1] <= screen[1]);
    }
    assert_eq!(
        configuration_size(&WindowPreferences::default(), Some([1200.0, 300.0])),
        [840.0, 300.0]
    );
    assert_eq!(
        configuration_size(&WindowPreferences::default(), Some([500.0, 900.0])),
        [500.0, 640.0]
    );
}

#[test]
fn configuration_rejects_invalid_saved_and_monitor_dimensions_independently() {
    use gh_ticker::window_layout::configuration_size;
    let invalid = WindowPreferences {
        width: f32::NAN,
        height: Some(f32::INFINITY),
    };
    assert_eq!(
        configuration_size(&invalid, Some([f32::NAN, -10.0])),
        [840.0, 640.0]
    );
    assert_eq!(
        configuration_size(&invalid, Some([400.0, f32::INFINITY])),
        [400.0, 640.0]
    );
    assert_eq!(
        configuration_size(
            &WindowPreferences {
                width: 9000.0,
                height: Some(9000.0)
            },
            None
        ),
        [1600.0, 1200.0]
    );
}
