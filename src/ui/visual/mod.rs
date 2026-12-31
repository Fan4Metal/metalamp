//! The player bar's display: one of the visualizations (`Visual`, a
//! setting), chosen by the right button on it, the next one by a click.
//! `Visualizer` hands the samples heard at this moment (`audio::vis::Tap`:
//! mid and, for a stereo scene, side) to the analysis (`audio::analysis`),
//! then both to the scene shown (`scene::Scene`, made by `scene_for`),
//! which paints itself. Paused, the scenes stand; stopped, they fade or
//! roll silence out. "No visualization" (`logo`) shows the app icon and
//! the name; switched off in the settings, nothing is painted
//! (`player_bar::visual_display`).

// What the scenes share: the trait and the sound they hear, the drawing,
// the notes told apart, the noises.
pub mod draw;
pub mod listener;
pub mod noise;
pub mod scene;

// The scenes.
pub mod aurora;
pub mod autumn;
pub mod battle;
pub mod cloth;
pub mod discharge;
pub mod disco;
pub mod fire;
pub mod fireworks;
pub mod goniometer;
pub mod harp;
pub mod hyperspace;
pub mod lightning;
pub mod logo;
pub mod marble;
pub mod new_year;
pub mod piano;
pub mod quicksilver;
pub mod relief;
pub mod ribbons;
pub mod ridges;
pub mod ripples;
pub mod sand;
pub mod season;
pub mod scope;
pub mod spectrogram;
pub mod spectrum;
pub mod spotlight;
pub mod spring;
pub mod staff;
pub mod star_gate;
pub mod strata;
pub mod strings;
pub mod summer;
pub mod synthwave;
pub mod vortex;
pub mod waveform;
pub mod wings;

use std::time::Instant;

use egui::{Painter, Rect, Vec2};

use crate::audio::analysis::Analysis;
pub use crate::audio::analysis::{AHEAD_S, FETCH};
use crate::audio::vis::Heard;
use crate::palette;
use crate::settings::Visual;
use scene::{Scene, Sound, scene_for};

pub struct Visualizer {
    /// The analysis of the sound heard, which every scene reads; it goes
    /// on when another visualization is chosen.
    analysis: Analysis,
    /// The scene shown (`scene_for`).
    scene: Box<dyn Scene>,
    last: Instant,
    shown: Visual,
}

impl Default for Visualizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Visualizer {
    pub fn new() -> Visualizer {
        Visualizer {
            analysis: Analysis::new(),
            scene: scene_for(Visual::default()),
            last: Instant::now(),
            shown: Visual::default(),
        }
    }

    /// Moves `visual` on with the `FETCH` frames heard now (`None`:
    /// nothing is heard) and, for a stereo scene, their side, for a
    /// display of `size` (`None`: none shown). The analysis
    /// (`Analysis::feed`) moves on first, working out what the scene
    /// asks for (`Scene::needs`); the scene hears the frames and the
    /// analysis (`Sound`).
    #[cfg(test)]
    pub fn feed(
        &mut self,
        visual: Visual,
        heard: Option<(&[f32], Heard)>,
        side: Option<&[f32]>,
        size: Option<Vec2>,
    ) {
        self.feed_ahead(visual, heard, 0, side, size);
    }

    /// As `feed`, the frames (and the side) followed by `ahead` written
    /// after those heard (`audio::vis::Tap::latest_ahead`), which only the
    /// analysis looks into (`Analysis::feed_ahead`).
    pub fn feed_ahead(
        &mut self,
        visual: Visual,
        heard: Option<(&[f32], Heard)>,
        ahead: usize,
        side: Option<&[f32]>,
        size: Option<Vec2>,
    ) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.switch(visual);
        let all = heard.filter(|(s, h)| s.len() >= spectrum::N + ahead && h.rate > 0);
        let ahead = if all.is_some() { ahead } else { 0 };
        let heard = all.map(|(s, h)| (&s[..s.len() - ahead], h));
        let side = side.and_then(|d| d.get(..d.len().checked_sub(ahead)?));
        let Some(size) = size else {
            self.analysis.skip(heard.map(|(_, h)| h), dt);
            return;
        };
        self.analysis.feed_ahead(all, ahead, dt, self.scene.needs(size));
        let stereo = self.scene.stereo();
        let sound = Sound {
            clock: self.analysis.clock(),
            heard,
            side: side.filter(|d| stereo && heard.is_some_and(|(s, _)| d.len() == s.len())),
            analysis: &self.analysis,
        };
        palette::on_screen(|| self.scene.hear(&sound, size));
    }

    /// Where the last segment (a track, a place sought) starts in the tap's
    /// count: the tempo is followed anew from there (`Analysis::set_segment`).
    pub fn set_segment(&mut self, at: u64) {
        self.analysis.set_segment(at);
    }

    /// Whether the scene of `visual` wants the side of the samples heard
    /// (`Sound::side`), which the app then asks the tap for.
    pub fn wants_stereo(&mut self, visual: Visual) -> bool {
        self.switch(visual);
        self.scene.stereo()
    }

    /// Shows `visual`: another one than shown starts anew, the last one's
    /// state gone; the analysis goes on.
    fn switch(&mut self, visual: Visual) {
        if visual != self.shown {
            self.scene = scene_for(visual);
            self.shown = visual;
        }
    }

    /// The scene shown, if it is a `T` (tests look into it).
    #[cfg(test)]
    fn scene_as<T: Scene>(&mut self) -> Option<&mut T> {
        let scene: &mut dyn std::any::Any = &mut *self.scene;
        scene.downcast_mut()
    }

    /// Something still shows: keep repainting.
    pub fn active(&self) -> bool {
        self.scene.active()
    }

    /// Paints the visualization in `rect`, in the display's colours (dark
    /// in any theme, `palette::on_screen`).
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        palette::on_screen(|| self.scene.paint(painter, rect));
    }
}

#[cfg(test)]
pub(crate) mod tests;
