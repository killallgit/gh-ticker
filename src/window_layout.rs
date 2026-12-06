use serde::{Deserialize, Serialize};

pub const WIDTH: f32 = 420.0;
pub const HEIGHT: f32 = 480.0;
pub const BAR_HEIGHT: f32 = 28.0;
pub const OUTER_INSET: f32 = 8.0;
// The expanded stream starts with flush chrome; only its bottom edge is inset.
pub const STREAM_INSET_HEIGHT: f32 = OUTER_INSET;
pub const CONFIG_INSET_HEIGHT: f32 = 2.0 * OUTER_INSET;
pub const COLLAPSED_HEIGHT: f32 = BAR_HEIGHT + 2.0 * OUTER_INSET;
pub const FOOTER_HEIGHT: f32 = 30.0;
pub const MIN_WIDTH: f32 = 320.0;
pub const MAX_WIDTH: f32 = 1600.0;
pub const MAX_HEIGHT: f32 = 1200.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPreferences {
    pub width: f32,
    pub height: Option<f32>,
}
impl Default for WindowPreferences {
    fn default() -> Self {
        Self {
            width: WIDTH,
            height: None,
        }
    }
}

/// Fit both dimensions, even when a screen is smaller than our normal minimum.
pub fn clamp_to_monitor(size: [f32; 2], monitor: Option<[f32; 2]>) -> [f32; 2] {
    let Some(monitor) = monitor else { return size };
    std::array::from_fn(|axis| {
        if monitor[axis].is_finite() && monitor[axis] > 0.0 {
            size[axis].min(monitor[axis])
        } else {
            size[axis]
        }
    })
}

pub fn configuration_size(preferences: &WindowPreferences, monitor: Option<[f32; 2]>) -> [f32; 2] {
    let width = if preferences.width.is_finite() && preferences.width >= 640.0 {
        preferences.width.clamp(640.0, MAX_WIDTH)
    } else {
        840.0
    };
    let height = preferences
        .height
        .filter(|height| height.is_finite())
        .unwrap_or(640.0)
        .clamp(400.0, MAX_HEIGHT);
    clamp_to_monitor([width, height], monitor)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Stream,
    Repositories,
    Types,
    People,
    Settings,
}
impl Surface {
    fn index(self) -> usize {
        self as usize
    }
    pub fn min_height(self) -> f32 {
        if self == Self::Stream { 160.0 } else { 220.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentPart {
    Toolbar,
    Body,
    SettingsHeader,
    Note,
}

#[derive(Debug, Clone, Copy, Default)]
struct Measurements {
    toolbar: Option<f32>,
    body: Option<f32>,
    header: Option<f32>,
    note: Option<f32>,
}

#[derive(Debug, Default)]
pub struct LayoutMeasurements {
    surfaces: [Measurements; 5],
}

impl LayoutMeasurements {
    pub fn record(&mut self, surface: Surface, part: ContentPart, height: f32) -> bool {
        if !height.is_finite() || height < 0.0 {
            return false;
        }
        let measured = &mut self.surfaces[surface.index()];
        let slot = match part {
            ContentPart::Toolbar => &mut measured.toolbar,
            ContentPart::Body => &mut measured.body,
            ContentPart::SettingsHeader => &mut measured.header,
            ContentPart::Note => &mut measured.note,
        };
        if slot.is_some_and(|previous| (previous - height).abs() < 0.5) {
            return false;
        }
        *slot = Some(height);
        true
    }

    pub fn size(
        &self,
        surface: Surface,
        preferences: &WindowPreferences,
        collapsed: bool,
        monitor_height: Option<f32>,
    ) -> [f32; 2] {
        let width = if preferences.width.is_finite() {
            preferences.width.clamp(MIN_WIDTH, MAX_WIDTH)
        } else {
            WIDTH
        };
        if collapsed {
            return [width, COLLAPSED_HEIGHT];
        }
        if let Some(height) = preferences.height.filter(|height| height.is_finite()) {
            return [width, height.clamp(surface.min_height(), MAX_HEIGHT)];
        }
        let measured = self.surfaces[surface.index()];
        let natural = match surface {
            Surface::Stream => measured
                .toolbar
                .zip(measured.body)
                .map(|(toolbar, body)| toolbar + body),
            Surface::Settings => measured
                .header
                .zip(measured.body)
                .map(|(header, body)| header + body),
            _ => measured
                .header
                .zip(measured.toolbar)
                .zip(measured.body.zip(measured.note))
                .map(|((header, toolbar), (body, note))| header + toolbar + body + note),
        };
        let cap = if surface == Surface::Stream {
            640.0_f32
        } else {
            760.0_f32
        };
        let cap = monitor_height
            .filter(|height| height.is_finite() && *height > 0.0)
            .map_or(cap, |height| cap.min(height * 0.85))
            .max(surface.min_height());
        let inset_height = if surface == Surface::Stream {
            STREAM_INSET_HEIGHT
        } else {
            CONFIG_INSET_HEIGHT
        };
        let height = natural
            .map_or(HEIGHT, |height| {
                height + BAR_HEIGHT + FOOTER_HEIGHT + inset_height
            })
            .ceil()
            .clamp(surface.min_height(), cap);
        [width, height]
    }
}
