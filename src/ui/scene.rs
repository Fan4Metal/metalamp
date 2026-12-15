//! The visualizations as scenes: each a `Scene` that takes the sound heard
//! (`Sound`: the clock, the samples and what the analysis found in them)
//! and paints itself, the visualizer (`visual::Visualizer`) holding the one
//! shown. A new visualization is a type implementing `Scene`, a variant of
//! `settings::Visual` (its key in `settings.json`, its name and its own
//! colours, `palette::scheme`) and its arm in `scene_for`.

use std::any::Any;

use egui::{Painter, Rect, Vec2};

use crate::audio::analysis::{Analysis, Clock, Needs, Pulse};
use crate::audio::vis::Heard;
use crate::settings::Visual;

/// The sound heard at a frame of the display, as a scene sees it.
pub struct Sound<'a> {
    pub clock: Clock,
    /// The `FETCH` frames heard now and where they end (`None`: nothing is
    /// heard).
    pub heard: Option<(&'a [f32], Heard)>,
    pub analysis: &'a Analysis,
}

impl Sound<'_> {
    /// The levels of `bands` bands heard now (`None`: nothing is heard).
    pub fn levels(&self, bands: usize) -> Option<Vec<f32>> {
        self.heard.map(|_| self.analysis.levels(bands))
    }

    /// The levels of `bands` bands heard now and the seconds heard since
    /// the frame before (`None`: nothing is heard).
    pub fn levels_heard(&self, bands: usize) -> Option<(Vec<f32>, f32)> {
        self.levels(bands).map(|l| (l, self.clock.elapsed()))
    }

    /// The beat (`Analysis::pulse`).
    pub fn pulse(&self) -> Pulse {
        self.analysis.pulse()
    }

    /// The notes started in each group of the scene's `Needs::onsets`
    /// since the frame before, as many as its groups (0: none).
    pub fn starts(&self, groups: usize) -> Vec<f32> {
        let mut starts = self.analysis.starts().to_vec();
        starts.resize(groups, 0.0);
        starts
    }
}

/// A visualization.
pub trait Scene: Any {
    /// What the scene wants of the analysis, for a display of `size`.
    fn needs(&self, _size: Vec2) -> Needs {
        Needs::default()
    }

    /// The scene wants the side of the samples heard (`Sound::side`).
    fn stereo(&self) -> bool {
        false
    }

    /// Moves on with the sound heard at this frame, for a display of
    /// `size`.
    fn hear(&mut self, sound: &Sound, size: Vec2);

    /// Paints the scene in `rect`.
    fn paint(&mut self, painter: &Painter, rect: Rect);

    /// Something still shows: keep repainting.
    fn active(&self) -> bool;
}

/// The scene of `visual`.
pub fn scene_for(visual: Visual) -> Option<Box<dyn Scene>> {
    use crate::ui::*;
    Some(match visual {
        Visual::Aurora => Box::new(aurora::Aurora::new()),
        Visual::Cloth => Box::new(cloth::Cloth::new()),
        Visual::Fire => Box::new(fire::Fire::new()),
        Visual::Fireworks => Box::new(fireworks::Fireworks::new()),
        Visual::Harp => Box::new(harp::Harp::new()),
        Visual::Hyperspace => Box::new(hyperspace::Hyperspace::new()),
        Visual::Lightning => Box::new(lightning::Lightning::new()),
        Visual::Ribbons => Box::new(ribbons::Ribbons::new()),
        Visual::Ripples => Box::new(ripples::Ripples::new()),
        Visual::Strata => Box::new(strata::Strata::new()),
        Visual::Synthwave => Box::new(synthwave::Synthwave::new()),
        _ => return None,
    })
}
