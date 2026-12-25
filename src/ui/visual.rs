//! The player bar's display: one of the visualizations (`Visual`, a
//! setting), chosen by the right button on it, the next one by a click.
//! `Visualizer` hands the samples heard at this moment (`audio::vis::Tap`:
//! mid and, for a stereo scene, side) to the analysis (`audio::analysis`),
//! then both to the scene shown (`scene::Scene`, made by `scene_for`),
//! which paints itself. Paused, the scenes stand; stopped, they fade or
//! roll silence out. "No visualization" (`logo`) shows the app icon and
//! the name; switched off in the settings, nothing is painted
//! (`player_bar::visual_display`).

use std::time::Instant;

use egui::{Painter, Rect, Vec2};

use crate::audio::analysis::Analysis;
pub use crate::audio::analysis::{AHEAD_S, FETCH};
use crate::audio::vis::Heard;
use crate::settings::Visual;
use crate::ui::scene::{Scene, Sound, scene_for};
use crate::ui::spectrum;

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
        self.scene.hear(&sound, size);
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

    /// Paints the visualization in `rect`.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        self.scene.paint(painter, rect);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ui::ridges::{Ridges, ridge_lines};
    use crate::ui::spectrogram::Spectrogram;
    use crate::ui::spectrum::Analyzer;
    use crate::palette;
    use egui::pos2;
    use crate::ui::staff::Staff;
    use crate::audio::analysis::notes;
    use crate::ui::sand::Sand;
    use crate::ui::vortex::Vortex;
    use crate::ui::waveform::Waveform;
    use crate::audio::analysis::music::music;
    use std::f32::consts::PI;

    /// The analyzer's `bands` levels of 20 s of a real file
    /// (`METALAMP_SAMPLE`, from `METALAMP_FROM` s, 60 by default), 50 a
    /// second: for checking by hand how a scene follows music.
    pub(crate) fn real_file_levels(bands: usize) -> Vec<Vec<f32>> {
        let (mono, rate) = real_file_mono();
        let mut analyzer = Analyzer::new();
        let step = rate as usize / 50;
        (spectrum::N..=mono.len())
            .step_by(step)
            .map(|end| analyzer.levels(&mono[end - spectrum::N..end], rate, bands))
            .collect()
    }

    /// 20 s of a real file mixed to mono, and its rate (`METALAMP_SAMPLE`,
    /// from `METALAMP_FROM` s, 60 by default).
    pub(crate) fn real_file_mono() -> (Vec<f32>, u32) {
        let (mid, _, rate) = real_file_stereo();
        (mid, rate)
    }

    fn real_file_stereo() -> (Vec<f32>, Vec<f32>, u32) {
        use crate::audio::decoder::{Decoder, SECOND};
        let path = std::env::var_os("METALAMP_SAMPLE").expect("METALAMP_SAMPLE");
        let from: f32 = std::env::var("METALAMP_FROM")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60.0);
        let _com = crate::audio::mf::com_init_mta();
        let _mf = crate::audio::mf::Mf::start().unwrap();
        let mut decoder = Decoder::open(std::path::Path::new(&path)).unwrap();
        decoder.seek((from * SECOND as f32) as i64).unwrap();
        let (rate, channels) = (decoder.rate, usize::from(decoder.channels.max(1)));
        let mut mono = Vec::new();
        let mut side = Vec::new();
        while mono.len() < rate as usize * 20 {
            let Some(block) = decoder.next().unwrap() else {
                break;
            };
            for f in block.chunks_exact(channels) {
                mono.push(f.iter().sum::<f32>() / channels as f32);
                side.push((f[0] - f.get(1).copied().unwrap_or(f[0])) / channels as f32);
            }
        }
        (mono, side, rate)
    }

    /// When sound sand changes its figure, fed `music` (its chord changes
    /// each bar: A, D, B, G) or `METALAMP_SAMPLE`: the time, the figure's
    /// root and the seconds since the last kick (0: on a kick).
    /// `cargo test --release sand_figures -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn sand_figures() {
        let (sound, rate) = if std::env::var_os("METALAMP_SAMPLE").is_some() {
            real_file_mono()
        } else {
            ((0..FETCH + 48_000 * 16).map(music).collect(), 48_000)
        };
        let step = rate as usize / 50;
        let mut v = Visualizer::new();
        let size = Vec2::new(760.0, 118.0);
        let mut last = usize::MAX;
        let mut end = FETCH;
        while end + step <= sound.len() {
            end += step;
            let s = &sound[end - FETCH..end];
            v.last = Instant::now() - std::time::Duration::from_millis(20);
            v.feed(Visual::Sand, Some((s, Heard { rate, end: end as u64 })), None, Some(size));
            let (figure, since_kick) = v.scene_as::<Sand>().unwrap().figure();
            if figure != last {
                let t = end as f32 / rate as f32;
                let loud = v.scene_as::<Sand>().unwrap().loud();
                println!("{t:6.2} s  {:2}  kick {since_kick:.2} s before, loudness {loud:.2}", notes::NAMES[figure]);
                last = figure;
            }
        }
    }

    /// Sound sand's twelve figures fed a steady tone, drawn by hand into a
    /// PNG sheet: `METALAMP_FRAMES=<file.png> cargo test sand_sheet --
    /// --ignored` (`METALAMP_ACT=<0..2>`: how fine they are, 1 by default).
    #[test]
    #[ignore]
    fn sand_sheet() {
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let fine = std::env::var("METALAMP_ACT").ok().and_then(|n| n.parse().ok()).unwrap_or(1);
        let size = Vec2::new(760.0, 118.0);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(1.3);
        let mut frames = Vec::new();
        for figure in 0..12 {
            let mut v = Visualizer::new();
            for frame in 0..60 {
                let end = FETCH + 960 * frame;
                let s = sine(220.0, 48_000, FETCH, end - FETCH);
                v.last = Instant::now() - std::time::Duration::from_millis(20);
                v.feed(Visual::Sand, Some((&s, Heard { rate: 48_000, end: end as u64 })), None, Some(size));
                if frame == 5 {
                    v.scene_as::<Sand>().unwrap().show(figure, fine);
                }
            }
            frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }

    fn sine(f: f32, rate: u32, n: usize, offset: usize) -> Vec<f32> {
        (offset..offset + n)
            .map(|i| 0.5 * (2.0 * PI * f * i as f32 / rate as f32).sin())
            .collect()
    }

    /// What a frame of each visualization costs in a full bar's display,
    /// filled: the feed, the painting and egui's tessellation. Run with
    /// `cargo test --release paint_costs -- --ignored --nocapture`;
    /// `METALAMP_SAMPLE=<file>` for its sound in place of steady tones, in
    /// which the scenes of beats and notes stay nearly empty.
    #[test]
    #[ignore]
    fn paint_costs() {
        use std::time::{Duration, Instant};
        let file = std::env::var_os("METALAMP_SAMPLE").map(|_| real_file_stereo());
        let rate = file.as_ref().map_or(48000, |f| f.2);
        let step = u64::from(rate / 50);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(760.0, 118.0));
        // Many bands lit: sines across the range, a little noise.
        let mut seed = 1u32;
        let sound = |offset: usize, seed: &mut u32| -> Vec<f32> {
            if let Some((mono, ..)) = &file {
                return mono[offset..offset + FETCH].to_vec();
            }
            (offset..offset + FETCH)
                .map(|i| {
                    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = (*seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
                    let t = i as f32 / rate as f32;
                    [55.0, 110.0, 220.0, 440.0, 880.0, 1760.0, 3520.0, 7040.0]
                        .iter()
                        .map(|f| 0.08 * (2.0 * PI * f * t).sin())
                        .sum::<f32>()
                        + 0.05 * noise
                })
                .collect()
        };
        for visual in Visual::ALL {
            let mut v = Visualizer::new();
            let ctx = egui::Context::default();
            let mut end = 10_000u64;
            // Filled: a few seconds of frames at 50 a second.
            for _ in 0..300 {
                end += step;
                let s = sound(end as usize, &mut seed);
                // The scene must advance by 20 ms even in this tight
                // loop; otherwise fire and fireworks stay nearly empty.
                v.last = Instant::now() - Duration::from_millis(20);
                v.feed(
                    visual,
                    Some((&s, Heard { rate, end })),
                    Some(&s),
                    Some(rect.size()),
                );
            }
            // METALAMP_ACT=1: the hyperspace's tunnel.
            if std::env::var("METALAMP_ACT").is_ok_and(|n| n == "1")
                && let Some(h) = v.scene_as::<crate::ui::hyperspace::Hyperspace>()
            {
                h.jump();
            }
            // METALAMP_ACT=<n>: the star gate's act, from 0.
            if let Some(act) = std::env::var("METALAMP_ACT").ok().and_then(|n| n.parse().ok())
                && let Some(gate) = v.scene_as::<crate::ui::star_gate::StarGate>()
            {
                gate.play(act, None);
            }
            let (mut feed, mut paint, mut tess) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
            let (mut vertices, frames) = (0, 100);
            for _ in 0..frames {
                end += step;
                let s = sound(end as usize, &mut seed);
                v.last = Instant::now() - Duration::from_millis(20);
                let t = Instant::now();
                v.feed(
                    visual,
                    Some((&s, Heard { rate, end })),
                    Some(&s),
                    Some(rect.size()),
                );
                feed += t.elapsed();
                let mut painted = Duration::ZERO;
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let t = Instant::now();
                    v.paint(ui.painter(), rect);
                    painted = t.elapsed();
                });
                paint += painted;
                // This benchmark ends at tessellation, without a GPU upload.
                out.textures_delta.clear();
                let t = Instant::now();
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                tess += t.elapsed();
                vertices = vertices.max(
                    prims
                        .iter()
                        .map(|p| match &p.primitive {
                            egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                            _ => 0,
                        })
                        .sum(),
                );
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.0 / frames as f64;
            println!(
                "{:<12} feed {:.3} ms, paint {:.3} ms, tessellate {:.3} ms, {} vertices at most",
                format!("{visual:?}"),
                ms(feed),
                ms(paint),
                ms(tess),
                vertices
            );
        }
    }

    #[test]
    fn the_waveform_rolls_with_the_frames_heard() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let size = Some(Vec2::new(200.0, 80.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 10_000 })),
            None,
            size,
        );
        let columns = |v: &mut Visualizer| v.scene_as::<Waveform>().unwrap().columns.len();
        // The first frame only learns where the sound is.
        assert_eq!(columns(&mut v), 0);
        // 100 ms later: five columns of 20 ms, each peaking at 0.5 with
        // the RMS of a sine.
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(columns(&mut v), 5);
        for c in &v.scene_as::<Waveform>().unwrap().columns {
            assert!((c.peak - 0.5).abs() < 0.01, "{}", c.peak);
            assert!((c.rms - 0.5 / 2f32.sqrt()).abs() < 0.01, "{}", c.rms);
        }
        // Paused: the same end, nothing new.
        v.feed(
            Visual::Waveform,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(columns(&mut v), 5);
        assert!(v.active());
        // Another visualization starts afresh.
        v.feed(Visual::Spectrum, None, None, size);
        v.feed(Visual::Waveform, None, None, size);
        assert_eq!(columns(&mut v), 0);
    }

    #[test]
    fn the_ridges_add_a_line_every_50_ms_and_roll_out_when_stopped() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let size = Some(Vec2::new(400.0, 90.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 10_000 })),
            None,
            size,
        );
        assert!(v.scene_as::<Ridges>().unwrap().lines.is_empty());
        // 100 ms: two lines of 100 points, the band of 1 kHz loudest (its
        // neighbours averaged in).
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 14_800 })),
            None,
            size,
        );
        assert_eq!(v.scene_as::<Ridges>().unwrap().lines.len(), 2);
        assert_eq!(v.scene_as::<Ridges>().unwrap().lines[0].len(), 100);
        assert!(v.scene_as::<Ridges>().unwrap().lines[0].iter().any(|&l| l > 0.5));
        // 25 ms more: half the way on to the next places, the line heard
        // now coming up in front.
        v.feed(
            Visual::Ridges,
            Some((&s, Heard { rate, end: 16_000 })),
            None,
            size,
        );
        assert_eq!(v.scene_as::<Ridges>().unwrap().lines.len(), 2);
        assert!((v.scene_as::<Ridges>().unwrap().moved - 0.5).abs() < 0.01, "{}", v.scene_as::<Ridges>().unwrap().moved);
        assert_eq!(v.scene_as::<Ridges>().unwrap().live.len(), 100);
        // Never more than the display holds.
        for i in 1..20 {
            let end = 14_800 + i * 8000;
            v.feed(Visual::Ridges, Some((&s, Heard { rate, end })), None, size);
        }
        assert_eq!(v.scene_as::<Ridges>().unwrap().lines.len(), ridge_lines(90.0));
        // Stopped: silent lines push the sound out, then nothing is left.
        for _ in 0..ridge_lines(90.0) + 2 {
            v.scene_as::<Ridges>().unwrap().roll.idle = 1.0;
            v.feed(Visual::Ridges, None, None, size);
        }
        assert!(!v.active());
    }

    #[test]
    fn the_scope_shows_a_sweep_then_its_afterglow_fades() {
        let mut v = Visualizer::new();
        let rate = 48000;
        let s = sine(1000.0, rate, FETCH, 7);
        // The first frame only learns where the sound is; the next one,
        // with frames new, sweeps.
        for end in [FETCH as u64, FETCH as u64 + 960] {
            v.feed(
                Visual::Scope,
                Some((&s, Heard { rate, end })),
                None,
                Some(Vec2::new(300.0, 80.0)),
            );
        }
        assert!(v.active());
        // Stopped: the afterglow fades.
        for _ in 0..20 {
            v.last = Instant::now() - std::time::Duration::from_millis(20);
            v.feed(Visual::Scope, None, None, Some(Vec2::new(300.0, 80.0)));
        }
        assert!(!v.active());
    }

    #[test]
    fn the_spectrogram_adds_a_column_every_20_ms() {
        let mut v = Visualizer::new();
        let rate = 44100;
        let size = Some(Vec2::new(100.0, 40.0));
        let s = sine(1000.0, rate, FETCH, 0);
        v.feed(
            Visual::Spectrogram,
            Some((&s, Heard { rate, end: 50_000 })),
            None,
            size,
        );
        v.feed(
            Visual::Spectrogram,
            Some((
                &s,
                Heard {
                    rate,
                    end: 50_000 + 2205,
                },
            )),
            None,
            size,
        );
        assert_eq!(v.scene_as::<Spectrogram>().unwrap().history.len(), 2);
        let column = &v.scene_as::<Spectrogram>().unwrap().history[0];
        assert_eq!(column.len(), 40);
        // The loudest row is the band of 1 kHz, about 3/5 of the way up
        // the bands of 40 Hz to 16 kHz.
        let (loudest, _) = column
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((20..28).contains(&loudest), "{loudest}");
    }

    #[test]
    fn the_spectrogram_keeps_attacks_between_display_updates() {
        let mut v = Visualizer::new();
        let rate = 48_000;
        let size = Some(Vec2::new(300.0, 40.0));
        let mut sound = vec![0.0; FETCH + 5040];
        sound[FETCH + 960..FETCH + 1920].copy_from_slice(&sine(70.0, rate, 960, 0));
        // 105 ms elapse in a single frame, covering a 20 ms hit.
        for end in [FETCH, sound.len()] {
            let heard = Heard { rate, end: end as u64 };
            v.feed(Visual::Spectrogram, Some((&sound[end - FETCH..end], heard)), None, size);
        }
        assert_eq!(v.scene_as::<Spectrogram>().unwrap().history.len(), 5);
        assert!(v.scene_as::<Spectrogram>().unwrap().history[0].iter().all(|&l| l == 0.0));
        assert!(v.scene_as::<Spectrogram>().unwrap().history[2].iter().any(|&l| l > 0.5));
        assert!(v.scene_as::<Spectrogram>().unwrap().history[4].iter().all(|&l| l == 0.0));
        // No beat told yet: the picker learns the scale in its first 0.3 s
        // (`flux::Tuning::warm_s`); beats over long frames are
        // `analysis::tests::beats_follow_the_kicks_in_music`.
    }

    /// Frames between two steps of the device's clock hear nothing new:
    /// the live spectrum falls as far at 100 frames a second, every other
    /// frame such, as at 50.
    #[test]
    fn the_live_spectrogram_falls_alike_at_any_frame_rate() {
        let rate = 48_000;
        let size = Some(Vec2::new(300.0, 40.0));
        let tone = sine(70.0, rate, FETCH, 0);
        let silence = vec![0.0; FETCH];
        let run = |every_ms: u64, per_step: u64| {
            let mut v = Visualizer::new();
            let mut end = FETCH as u64;
            for _ in 0..2 {
                v.feed(Visual::Spectrogram, Some((&tone, Heard { rate, end })), None, size);
                end += 960;
            }
            let lit = v.scene_as::<Spectrogram>().unwrap().live.iter().copied().fold(0.0, f32::max);
            // 200 ms of silence, the clock moving 20 ms at a time.
            for i in 1..=200 / every_ms {
                if i % per_step == 0 {
                    end += 960;
                }
                v.last = Instant::now() - std::time::Duration::from_millis(every_ms);
                v.feed(Visual::Spectrogram, Some((&silence, Heard { rate, end })), None, size);
            }
            (lit, v.scene_as::<Spectrogram>().unwrap().live.iter().copied().fold(0.0, f32::max))
        };
        let (lit, at_50) = run(20, 1);
        let (_, at_100) = run(10, 2);
        assert!(lit > 0.5 && at_50 > 0.0 && at_50 < lit - 0.3, "{lit} {at_50}");
        assert!((at_50 - at_100).abs() < 0.03, "{at_50} {at_100}");
    }

    #[test]
    fn a_note_is_written_stands_on_pause_and_flies_out_on_stop() {
        let mut v = Visualizer::new();
        let sound = sine(440.0, 48000, FETCH, 0);
        let size = Some(Vec2::new(164.0, 36.0));
        for i in 0..=100 {
            let h = Heard { rate: 48000, end: FETCH as u64 + i * 960 };
            v.feed(Visual::Chroma, Some((&sound, h)), None, size);
        }
        let written = |v: &mut Visualizer| v.scene_as::<Staff>().unwrap().written();
        let before = written(&mut v);
        assert_eq!(before.len(), 1);
        let (midi, length, sounding) = before[0];
        assert!(midi == 69 && sounding && (length - 2.0).abs() < 0.1, "{length}");
        let h = Heard { rate: 48000, end: FETCH as u64 + 100 * 960 };
        v.feed(Visual::Chroma, Some((&sound, h)), None, size);
        assert_eq!(before, written(&mut v));
        for _ in 0..40 {
            v.last = Instant::now() - std::time::Duration::from_millis(100);
            v.feed(Visual::Chroma, None, None, size);
        }
        assert!(!v.active());
    }

    /// Every visualization fed music, paused and stopped in displays from a
    /// point to a wide window's, at a low rate and the usual one, painted
    /// and tessellated: nothing panics (a display squeezed by the narrow
    /// bar, the mini player's least window, a strip being resized).
    #[test]
    fn every_visualization_takes_any_size() {
        use std::time::Duration;
        let sizes = [
            Vec2::new(1.0, 1.0),
            Vec2::new(7.0, 3.0),
            Vec2::new(40.0, 12.0),
            Vec2::new(176.0, 58.0),
            Vec2::new(30.0, 300.0),
            Vec2::new(1600.0, 160.0),
        ];
        const FRAMES: usize = 36;
        let ctx = egui::Context::default();
        for rate in [8000u32, 48_000] {
            let step = rate as usize / 50;
            // Playing for 20 frames, then paused (the same frames), then
            // stopped (none).
            let sound: Vec<f32> = (0..FETCH + 20 * step)
                .map(|i| music(i * 48_000 / rate as usize))
                .collect();
            for visual in Visual::ALL {
                for size in sizes {
                    let rect = Rect::from_min_size(pos2(5.0, 5.0), size);
                    let mut v = Visualizer::new();
                    for frame in 0..FRAMES {
                        let end = FETCH + frame.min(20) * step;
                        let s = &sound[end - FETCH..end];
                        let heard = (frame < 28).then_some((
                            s,
                            Heard {
                                rate,
                                end: end as u64,
                            },
                        ));
                        v.last = Instant::now() - Duration::from_millis(20);
                        v.feed(visual, heard, heard.map(|h| h.0), Some(size));
                        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                            v.paint(ui.painter(), rect);
                        });
                        out.textures_delta.clear();
                        ctx.tessellate(out.shapes, out.pixels_per_point);
                    }
                }
            }
        }
    }

    /// Frames of a visualization fed `music`, drawn by hand into a PNG
    /// sheet to look at: `METALAMP_FRAMES=<file.png>
    /// METALAMP_VISUAL=<settings name> cargo test --release visual_frames --
    /// --ignored` (`METALAMP_THEME=light` for the light theme,
    /// `METALAMP_SCHEME=#low,#middle,#high[,#light]` for one's own scheme).
    #[test]
    #[ignore]
    fn visual_frames() {
        use std::time::Duration;
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        let name = std::env::var("METALAMP_VISUAL").unwrap_or_else(|_| "waveform".into());
        let visual: Visual = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        let mut look = palette::Look::default();
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            look.theme = palette::Theme::Light;
        }
        // METALAMP_SCHEME=#low,#middle,#high[,#light]: the own scheme.
        if let Ok(scheme) = std::env::var("METALAMP_SCHEME") {
            let colours: Vec<u32> = scheme
                .split(',')
                .filter_map(|c| palette::parse_hex(c.trim()))
                .map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]))
                .collect();
            assert!(colours.len() >= 3, "METALAMP_SCHEME=#low,#middle,#high[,#light]");
            look.visual = palette::VisualColours::Scheme;
            look.scheme = palette::VisualScheme {
                low: colours[0],
                middle: colours[1],
                high: colours[2],
                peak: colours.get(3).copied(),
            };
        }
        palette::set(look);
        // METALAMP_SAMPLE=<file>: its sound (from METALAMP_FROM s) in place
        // of the made-up music.
        let (sound, side, rate) = if std::env::var_os("METALAMP_SAMPLE").is_some() {
            real_file_stereo()
        } else {
            let len = FETCH + 960 * 401;
            ((0..len).map(music).collect(), vec![0.0; len], 48_000)
        };
        let step = rate as usize / 50;
        let size = match std::env::var("METALAMP_DISPLAY").as_deref() {
            Ok("narrow") => Vec2::new(164.0, 36.0),
            Ok("full") => Vec2::new(760.0, 89.0),
            _ => Vec2::new(760.0, 118.0),
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        // METALAMP_FRAMES_EVERY=<n>: seven frames n apart (20 ms each; 25
        // by default), to see a quick move such as a lightning's stroke.
        let every: usize = std::env::var("METALAMP_FRAMES_EVERY")
            .ok()
            .and_then(|n| n.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(25);
        let mut v = Visualizer::new();
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        renderer.smooth = true;
        let mut frames = Vec::new();
        let mut end = FETCH as u64;
        for frame in 0..=250 + 6 * every {
            end += step as u64;
            if end as usize > sound.len() {
                break;
            }
            let s = &sound[end as usize - FETCH..end as usize];
            v.last = Instant::now() - Duration::from_millis(20);
            let d = &side[end as usize - FETCH..end as usize];
            v.feed(visual, Some((s, Heard { rate, end })), Some(d), Some(size));
            // METALAMP_ACT=<n>: the star gate's act, from 0.
            if frame == 200
                && let Some(act) = std::env::var("METALAMP_ACT").ok().and_then(|n| n.parse().ok())
                && let Some(gate) = v.scene_as::<crate::ui::star_gate::StarGate>()
            {
                gate.play(act, None);
            }
            if frame >= 250 && (frame - 250) % every == 0 {
                frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }

    /// The star gate's acts and the monolith's way up fed `music`, drawn by
    /// hand into a PNG sheet: `METALAMP_FRAMES=<file.png> cargo test
    /// star_gate_acts -- --ignored` (`METALAMP_THEME=light`,
    /// `METALAMP_DISPLAY=narrow`).
    #[test]
    #[ignore]
    fn star_gate_acts() {
        use crate::ui::star_gate::StarGate;
        use std::time::Duration;
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            palette::set(palette::Look {
                theme: palette::Theme::Light,
                ..Default::default()
            });
        }
        let rate = 48_000;
        let size = match std::env::var("METALAMP_DISPLAY").as_deref() {
            Ok("narrow") => Vec2::new(164.0, 36.0),
            _ => Vec2::new(760.0, 118.0),
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        let mut frames = Vec::new();
        for (act, slab) in [
            (0, None),
            (1, None),
            (2, None),
            (3, None),
            (4, None),
            (5, None),
            (0, Some(0.3)),
            (1, Some(0.55)),
            (0, Some(0.75)),
        ] {
            let mut v = Visualizer::new();
            let mut end = FETCH as u64;
            for _ in 0..=260 {
                end += 960;
                let s: Vec<f32> = (end as usize - FETCH..end as usize).map(music).collect();
                v.last = Instant::now() - Duration::from_millis(20);
                v.feed(Visual::StarGate, Some((&s, Heard { rate, end })), None, Some(size));
            }
            v.scene_as::<StarGate>().unwrap().play(act, slab);
            frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }

    /// Two frames of each of the vortex's scenes fed `music`, drawn by
    /// hand into a PNG sheet: `METALAMP_FRAMES=<file.png> cargo test
    /// vortex_scenes -- --ignored` (`METALAMP_THEME=light` for the light
    /// theme, `METALAMP_DISPLAY=narrow` for the narrow bar's display,
    /// `METALAMP_SAMPLE=<file>` for its sound).
    #[test]
    #[ignore]
    fn vortex_scenes() {
        use std::time::Duration;
        let out = std::env::var("METALAMP_FRAMES").expect("METALAMP_FRAMES=<file.png>");
        if std::env::var("METALAMP_THEME").is_ok_and(|t| t == "light") {
            palette::set(palette::Look {
                theme: palette::Theme::Light,
                ..Default::default()
            });
        }
        let (sound, side, rate) = if std::env::var_os("METALAMP_SAMPLE").is_some() {
            real_file_stereo()
        } else {
            let s: Vec<f32> = (0..FETCH + 960 * 301).map(music).collect();
            // A little of the bass on one side only.
            let side = s.iter().map(|x| x * 0.2).collect();
            (s, side, 48_000)
        };
        let step = rate as usize / 50;
        let size = match std::env::var("METALAMP_DISPLAY").as_deref() {
            Ok("narrow") => Vec2::new(164.0, 36.0),
            _ => Vec2::new(760.0, 118.0),
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
        let mut renderer = crate::ui::raster::Renderer::new(2.0);
        renderer.smooth = true;
        let mut frames = Vec::new();
        for scene in 0..Vortex::SCENES {
            let mut v = Visualizer::new();
            let mut end = FETCH;
            for frame in 0..=300 {
                end += step;
                let (s, d) = (&sound[end - FETCH..end], &side[end - FETCH..end]);
                v.last = Instant::now() - Duration::from_millis(20);
                let heard = Heard { rate, end: end as u64 };
                v.feed(Visual::Vortex, Some((s, heard)), Some(d), Some(size));
                if frame == 0 {
                    v.scene_as::<Vortex>().unwrap().play_scene(scene);
                }
                if frame == 250 || frame == 300 {
                    frames.push(renderer.frame(rect, palette::list_bg(), |p| v.paint(p, rect)));
                }
            }
        }
        crate::ui::raster::save(&out, &frames, renderer.pixels(size));
    }
}
