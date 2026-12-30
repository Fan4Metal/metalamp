//! The player: the playlist (`queue.rs`), the audio engine (`audio`), and
//! what joins them: which entry is heard, which is preloaded for a gapless
//! change, what a failure skips to, the volume.
//!
//! Each `Play` and `Preload` sent to the engine carries a token of its own,
//! mapped here to the playlist entry: an entry played twice in a row
//! (repeat one) starts anew with a new token, so its start is news.

pub mod loudness;
pub mod playlists;
pub mod queue;
pub mod title_format;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use crate::audio::dsp::{self, DspSettings};
use crate::audio::{self, Cmd, Engine, Event};
use crate::player::loudness::Loudness;
use crate::player::queue::{Queue, Repeat};

/// The longest crossfade, in seconds.
pub const MAX_CROSSFADE: u8 = 12;

/// The longest crossfade on a track chosen while another plays, in
/// seconds.
pub const MAX_MANUAL_CROSSFADE: f32 = 5.0;

/// The crossfade of a seek when it is on, in milliseconds.
pub const SEEK_CROSSFADE_MS: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Playing,
    Paused,
}

pub struct Player {
    engine: Engine,
    pub queue: Queue,
    pub status: Status,
    pub volume: u8,
    pub mute: bool,
    /// The entry heard (its id), while playing or paused.
    pub playing: Option<u64>,
    /// The external input plays (`play_live`): the name of its recording
    /// device. The playlist stays as it was; no entry is heard.
    pub live: Option<String>,
    /// The token of the external input's play.
    live_token: u64,
    /// When it was asked for, until its sound is heard (its device opens
    /// on a thread of the engine's; an antivirus may hold a program's
    /// first recording for minutes).
    live_opening: Option<std::time::Instant>,
    /// Why the external input asked for last could not play (the device's
    /// name and the error), until another play or a stop.
    pub live_failed: Option<(String, String)>,
    /// What the program playing into the external input says it plays
    /// (`win/sessions.rs`), while the external input plays.
    sessions: Option<crate::win::sessions::Watcher>,
    /// The buttons and a seek go to that program (the settings'
    /// `line_in_control`, `line_in_seek`).
    line_in_control: bool,
    line_in_seek: bool,
    /// Whether it played when last looked at (`poll`): the player follows
    /// its changes, a pause or a play in its own window.
    live_seen: Option<bool>,
    ctx: egui::Context,
    /// Tokens of the engine's `Play` and `Preload` to playlist entry ids.
    tokens: HashMap<u64, u64>,
    last_token: u64,
    /// The token of the last `Play`: a failure of one before it is old
    /// news (the user went on meanwhile).
    last_play: u64,
    /// The token and entry preloaded.
    preloaded: Option<(u64, u64)>,
    /// Failures one after the other: past the playlist's length, stop.
    failed_in_row: usize,
    /// The last failure, for the status line.
    pub error: Option<String>,
    /// The crossfade (ms; 0: none), and whether between tracks of one
    /// folder too (else an album plays gapless).
    crossfade_ms: u64,
    crossfade_in_albums: bool,
    /// The crossfade into a track chosen while another plays (ms; 0: the
    /// sound before fades out and the track starts).
    manual_crossfade_ms: u64,
    /// Stop when the track heard ends (Shift+V): nothing is preloaded;
    /// off again once it has stopped.
    pub stop_after: bool,
    /// Where to take up the entry (its id) the last run left off at (ms),
    /// when it is played next; any other play forgets it.
    pub resume: Option<(u64, u64)>,
    /// Stopped by a change of the playlist (`cut_off`): taking it back
    /// plays on. Stopped by hand or at the playlist's end, it does not.
    cut: bool,
    /// The tracks' loudness, for normalisation.
    loudness: Loudness,
    dsp: DspSettings,
}

/// What changed with the engine's events, for the app.
#[derive(Default)]
pub struct Changes {
    /// A new entry is heard (the title, the cover).
    pub track: bool,
    /// A play of an entry started (once per play: a seek or a pause is
    /// not one; a repeat of the same entry is).
    pub started: bool,
}

impl Player {
    pub fn new(
        ctx: &egui::Context,
        volume: u8,
        mute: bool,
        repeat: Repeat,
        shuffle: bool,
        device: String,
        dsp: DspSettings,
    ) -> Player {
        let engine = Engine::start(ctx.clone(), device, dsp.clone());
        let loudness = Loudness::load(ctx.clone());
        engine.set_gain(audio::gain_of(volume, mute));
        let mut queue = Queue::default();
        queue.repeat = repeat;
        queue.set_shuffle(shuffle);
        Player {
            engine,
            queue,
            status: Status::Stopped,
            volume,
            mute,
            playing: None,
            live: None,
            live_token: 0,
            live_opening: None,
            live_failed: None,
            sessions: None,
            line_in_control: true,
            line_in_seek: true,
            live_seen: None,
            ctx: ctx.clone(),
            tokens: HashMap::new(),
            last_token: 0,
            last_play: 0,
            preloaded: None,
            failed_in_row: 0,
            error: None,
            resume: None,
            stop_after: false,
            cut: false,
            crossfade_ms: 0,
            crossfade_in_albums: false,
            manual_crossfade_ms: 0,
            loudness,
            dsp,
        }
    }

    /// The loudness gain of `path` for the engine: known, or 1 while it
    /// is measured (the gain follows with `Cmd::Gain`); 1 when
    /// normalisation is off.
    fn gain_for(&mut self, path: &Path) -> f32 {
        if !self.dsp.normalize {
            return 1.0;
        }
        match self.loudness.get(path) {
            Some(m) => dsp::track_gain(m.lufs, m.peak, self.dsp.limiter_enabled()),
            None => {
                self.loudness.measure(path);
                1.0
            }
        }
    }

    /// The path of the entry a token stands for.
    fn path_of_token(&self, token: u64) -> Option<PathBuf> {
        let entry = *self.tokens.get(&token)?;
        let i = self.queue.index_of(entry)?;
        Some(self.queue.entries()[i].path.clone())
    }

    /// New processing settings for the engine; normalisation turned on
    /// gives the tracks open their gains.
    pub fn set_dsp(&mut self, dsp: &DspSettings) {
        // The tracks' gains anew: normalisation turned on, or the limiter
        // switched (it sets how far a quiet track is raised).
        let regain = dsp.normalize
            && (!self.dsp.normalize || dsp.limiter_enabled() != self.dsp.limiter_enabled());
        self.dsp = dsp.clone();
        // What was changed is to be heard.
        self.set_compare(false);
        self.engine.send(Cmd::Dsp(dsp.clone()));
        if regain {
            let live: Vec<(u64, PathBuf)> = self
                .tokens
                .keys()
                .filter_map(|&t| self.path_of_token(t).map(|p| (t, p)))
                .collect();
            for (token, path) in live {
                let gain = self.gain_for(&path);
                self.engine.send(Cmd::Gain { id: token, gain });
            }
        }
    }

    fn token_for(&mut self, entry: u64) -> u64 {
        self.last_token += 1;
        self.tokens.insert(self.last_token, entry);
        self.last_token
    }

    /// Play the playlist's entry at `index` from its start.
    pub fn play_index(&mut self, index: usize) {
        let Some(entry) = self.queue.entries().get(index).cloned() else {
            return;
        };
        self.queue.set_current(Some(index));
        let token = self.token_for(entry.id);
        self.last_play = token;
        self.live = None;
        self.live_failed = None;
        self.leave_live();
        self.preloaded = None;
        self.cut = false;
        let gain = self.gain_for(&entry.path);
        let fade_ms = if self.status == Status::Playing {
            self.manual_crossfade_ms
        } else {
            0
        };
        self.engine.send(Cmd::Play {
            id: token,
            path: entry.path,
            gain,
            fade_ms,
        });
        // The place the last run left this entry at.
        if let Some((id, ms)) = self.resume.take()
            && id == entry.id
        {
            self.engine.send(Cmd::Seek(ms));
        }
        self.status = Status::Playing;
        self.error = None;
    }

    /// The external input played: the recording device `device` (its id)
    /// called `name`. The track heard is left where it is: Play in the
    /// playlist takes it up there.
    pub fn play_live(&mut self, device: &str, name: &str) {
        if let Some(entry) = self.playing.filter(|_| self.live.is_none()) {
            self.resume = Some((entry, self.engine.position_ms()));
        }
        self.last_token += 1;
        let token = self.last_token;
        self.last_play = token;
        self.live_token = token;
        self.preloaded = None;
        self.playing = None;
        self.tokens.clear();
        self.live = Some(name.to_owned());
        self.live_opening = Some(std::time::Instant::now());
        self.live_failed = None;
        self.live_seen = None;
        self.sessions = Some(crate::win::sessions::Watcher::start(
            self.ctx.clone(),
            device.to_owned(),
        ));
        self.engine.send(Cmd::Live {
            id: token,
            device: device.to_owned(),
        });
        self.status = Status::Playing;
        self.error = None;
    }

    /// The playlist becomes `paths`, played from the one at `start`.
    pub fn play_paths(&mut self, paths: Vec<PathBuf>, start: usize) {
        if paths.is_empty() {
            return;
        }
        let start = start.min(paths.len() - 1);
        self.queue.replace(paths);
        self.queue.set_current(Some(start));
        // Shuffled: the order starts with the one chosen.
        let shuffle = self.queue.shuffle();
        self.queue.set_shuffle(shuffle);
        self.failed_in_row = 0;
        self.play_index(start);
    }

    /// `paths` at the playlist's end; played if nothing plays.
    pub fn enqueue(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let first = self.queue.add(paths);
        if self.status == Status::Stopped {
            self.play_index(first);
        } else {
            self.refresh_preload();
        }
    }

    /// `paths` put in the playlist at `at` (`next`: right after the
    /// current entry in the order of play); the index of the first.
    pub fn insert(&mut self, at: usize, paths: Vec<PathBuf>, next: bool) -> usize {
        let first = self.queue.insert(at, paths, next);
        self.refresh_preload();
        first
    }

    /// `paths` right after the current entry (Play next); played if
    /// nothing plays, as `enqueue`.
    pub fn play_next(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let at = self.queue.current().map_or(self.queue.len(), |c| c + 1);
        let first = self.insert(at, paths, true);
        if self.status == Status::Stopped {
            self.play_index(first);
        }
    }

    /// The playlist's entries at `indices` moved right after the current
    /// one; the index of the first.
    pub fn move_next(&mut self, indices: &[usize]) -> usize {
        let at = self.queue.move_next(indices);
        self.refresh_preload();
        at
    }

    /// The crossfade between tracks: `seconds` (0: none), between the
    /// tracks of one folder too or not. The track preloaded is preloaded
    /// again with it.
    pub fn set_crossfade(&mut self, seconds: u8, in_albums: bool) {
        let ms = u64::from(seconds.min(MAX_CROSSFADE)) * 1000;
        if (ms, in_albums) == (self.crossfade_ms, self.crossfade_in_albums) {
            return;
        }
        self.crossfade_ms = ms;
        self.crossfade_in_albums = in_albums;
        self.preloaded = None;
        self.refresh_preload();
    }

    /// The crossfade into a track chosen while another plays, in seconds
    /// (0: none).
    pub fn set_manual_crossfade(&mut self, seconds: f32) {
        self.manual_crossfade_ms = (seconds.clamp(0.0, MAX_MANUAL_CROSSFADE) * 1000.0) as u64;
    }

    /// A seek crossfades from the place left into the one sought
    /// (`SEEK_CROSSFADE_MS`), or not (the one fades out, the other in).
    pub fn set_seek_crossfade(&mut self, on: bool) {
        self.engine
            .send(Cmd::SeekFade(if on { SEEK_CROSSFADE_MS } else { 0 }));
    }

    /// The crossfade into `next` from the current entry (ms): none between
    /// tracks of one folder (an album, gapless) unless asked for.
    fn fade_into(&self, next: &Path) -> u64 {
        if self.crossfade_ms == 0 {
            return 0;
        }
        let same_folder = self
            .queue
            .current_entry()
            .is_some_and(|c| c.path.parent() == next.parent());
        if same_folder && !self.crossfade_in_albums {
            0
        } else {
            self.crossfade_ms
        }
    }

    /// Stop after the track heard, or not (Shift+V).
    pub fn toggle_stop_after(&mut self) {
        self.stop_after = !self.stop_after;
        self.refresh_preload();
    }

    pub fn toggle_pause(&mut self) {
        // The external input's program paused or played with it.
        let to_program = self.live_controls().filter(|c| c.pause).is_some();
        match self.status {
            Status::Playing if to_program => {
                self.engine.send(Cmd::Pause);
                self.status = Status::Paused;
                self.tell_program(crate::win::sessions::Command::Pause);
                return;
            }
            Status::Paused if to_program => {
                self.engine.send(Cmd::Resume);
                self.status = Status::Playing;
                self.tell_program(crate::win::sessions::Command::Play);
                return;
            }
            _ => {}
        }
        match self.status {
            Status::Playing => {
                self.engine.send(Cmd::Pause);
                self.status = Status::Paused;
            }
            Status::Paused => {
                self.engine.send(Cmd::Resume);
                self.status = Status::Playing;
            }
            Status::Stopped => self.play(),
        }
    }

    /// Play: the current entry, else the first.
    pub fn play(&mut self) {
        match self.status {
            Status::Paused => self.toggle_pause(),
            Status::Playing => {}
            Status::Stopped if self.queue.is_empty() => {}
            Status::Stopped => {
                if let Some(i) = self.queue.current().or_else(|| self.queue.after(None)) {
                    self.play_index(i);
                }
            }
        }
    }

    pub fn stop(&mut self) {
        self.engine.send(Cmd::Stop);
        self.status = Status::Stopped;
        self.playing = None;
        self.live = None;
        self.live_failed = None;
        self.leave_live();
        self.preloaded = None;
        self.cut = false;
        // A Started already on its way is of nothing now.
        self.tokens.clear();
    }

    /// Stopped because the playlist lost what was heard.
    pub fn cut_off(&mut self) {
        let heard = self.status != Status::Stopped;
        self.stop();
        self.cut = heard;
    }

    /// The playlist emptied: what it played stops; the external input,
    /// which is not the playlist's, plays on.
    pub fn clear_playlist(&mut self) {
        if self.live.is_none() {
            self.cut_off();
        }
        self.queue.clear();
    }

    /// The playlist as it was before the last change of it. What plays goes
    /// on when that list has it; else what was heard then is taken up
    /// where it was, played if it played and nothing but the change has
    /// silenced it since (Stop, a pause, the playlist's end: it stays
    /// silent). The external input is left alone.
    pub fn undo_playlist(&mut self) {
        let playing = self.playing.or(self.queue.current_entry().map(|e| e.id));
        let Some(place) = self.queue.undo() else {
            return;
        };
        if self.live.is_some() {
            return;
        }
        let held = playing.is_some_and(|id| self.queue.index_of(id).is_some());
        let plays_on = self.cut || self.status == Status::Playing;
        if self.status != Status::Stopped {
            if held {
                self.refresh_preload();
                return;
            }
            self.stop();
        }
        if let Some((id, ms, sounding)) = place
            && let Some(i) = self.queue.index_of(id)
        {
            self.queue.set_current(Some(i));
            self.resume = Some((id, ms));
            if sounding && plays_on {
                self.play_index(i);
            }
        }
    }

    /// The entry after the current one (round to the first with repeat
    /// all); with repeat one, still the next one: the button asks for it.
    pub fn next(&mut self) {
        if self.live.is_some() {
            if self.live_controls().is_some_and(|c| c.next) {
                self.tell_program(crate::win::sessions::Command::Next);
            }
            return;
        }
        let current = self.queue.current();
        let repeat = self.queue.repeat;
        if repeat == Repeat::One {
            self.queue.repeat = Repeat::Off;
        }
        let next = self.queue.after(current).or_else(|| {
            // The end: round to the start.
            self.queue.after(None)
        });
        self.queue.repeat = repeat;
        if let Some(i) = next {
            self.play_index(i);
        }
    }

    /// The start of the track when past its first 3 seconds, else the
    /// entry before.
    pub fn previous(&mut self) {
        if self.live.is_some() {
            if self.live_controls().is_some_and(|c| c.previous) {
                self.tell_program(crate::win::sessions::Command::Previous);
            }
            return;
        }
        if self.status != Status::Stopped && self.engine.position_ms() > 3000 {
            self.seek(0);
            return;
        }
        if let Some(i) = self.queue.before(self.queue.current()) {
            self.play_index(i);
        }
    }

    pub fn seek(&mut self, ms: u64) {
        if self.live.is_some() {
            if self.live_controls().is_some_and(|c| c.seek) {
                self.tell_program(crate::win::sessions::Command::Seek(ms));
            }
            return;
        }
        if self.status != Status::Stopped {
            self.engine.send(Cmd::Seek(ms));
        }
    }

    /// Seconds forward (or back) from the position.
    pub fn seek_by(&mut self, seconds: i64) {
        let at = self.position_ms() as i64 + seconds * 1000;
        let end = self.duration_ms() as i64;
        let at = if end > 0 { at.min(end - 500) } else { at };
        self.seek(at.max(0) as u64);
    }

    /// The position in the track heard; for the external input, in the
    /// track its program plays when it tells (`sessions::Timeline`), else
    /// the time since it started.
    pub fn position_ms(&self) -> u64 {
        match self.live_timeline() {
            Some(t) => t.now_ms(),
            None => self.engine.position_ms(),
        }
    }

    /// Where the track heard is, for its lyrics: the external input's
    /// time is that of its program's track, unknown when it does not
    /// tell, and not sought.
    pub fn lyrics_at(&self) -> crate::ui::lyrics::At {
        match self.live {
            Some(_) => crate::ui::lyrics::At {
                position_ms: self.live_timeline().map(|t| t.now_ms()),
                seekable: self.live_controls().is_some_and(|c| c.seek),
            },
            None => crate::ui::lyrics::At {
                position_ms: Some(self.engine.position_ms()),
                seekable: true,
            },
        }
    }

    /// The buttons and a seek given to the program playing into the
    /// external input or to MetalAMP (`line_in_control`, `line_in_seek`).
    pub fn set_line_in_control(&mut self, control: bool, seek: bool) {
        self.line_in_control = control;
        self.line_in_seek = seek;
    }

    /// What the external input's program is sent, while it plays: the
    /// buttons it takes, as the settings let them; a seek only when it
    /// tells where it is.
    pub fn live_controls(&self) -> Option<crate::win::sessions::Controls> {
        self.live.as_ref()?;
        let watcher = self.sessions.as_ref()?;
        let (_, c) = watcher.state()?;
        let timeline = watcher.timeline().is_some();
        Some(crate::win::sessions::Controls {
            previous: c.previous && self.line_in_control,
            next: c.next && self.line_in_control,
            pause: c.pause && self.line_in_control,
            seek: c.seek && self.line_in_seek && timeline,
        })
    }

    fn tell_program(&self, command: crate::win::sessions::Command) {
        if let Some(watcher) = &self.sessions {
            watcher.send(command);
        }
    }

    /// The external input left (a stop, a track played): its program,
    /// playing into the cable unheard, paused when it is controlled. The
    /// watcher that sends the pause, if one was sent.
    fn leave_live(&mut self) -> Option<crate::win::sessions::Watcher> {
        let watcher = self.sessions.take()?;
        let pause = self.line_in_control
            && watcher
                .state()
                .is_some_and(|(playing, c)| c.pause && playing != Some(false));
        if !pause {
            return None;
        }
        watcher.send(crate::win::sessions::Command::Pause);
        Some(watcher)
    }

    /// The program ends: the external input's program paused as a stop
    /// pauses it (it would play into the cable unheard), the pause waited
    /// for a moment, as the process ends with its thread. What is saved
    /// of the playlist is left as it is.
    pub fn close(&mut self) {
        if let Some(watcher) = self.leave_live() {
            watcher.finish(std::time::Duration::from_secs(1));
        }
    }

    /// The external input's program's timeline, while it plays and tells.
    fn live_timeline(&self) -> Option<crate::win::sessions::Timeline> {
        self.live.as_ref()?;
        self.sessions.as_ref()?.timeline()
    }

    /// Where playing is to be taken up from at the next start: the
    /// position while playing or paused, the place still waiting to be
    /// taken up, else 0.
    pub fn position_to_keep(&self) -> u64 {
        match self.status {
            // The external input's time is not the playlist's.
            _ if self.live.is_some() => self
                .resume
                .filter(|&(id, _)| self.queue.current_entry().is_some_and(|e| e.id == id))
                .map_or(0, |(_, ms)| ms),
            Status::Stopped => self
                .resume
                .filter(|&(id, _)| self.queue.current_entry().is_some_and(|e| e.id == id))
                .map_or(0, |(_, ms)| ms),
            _ => self.position_ms(),
        }
    }

    /// Play on `device` (its id; empty: the default) from now on.
    pub fn set_device(&self, device: &str) {
        self.engine.send(Cmd::Device(device.to_owned()));
    }

    /// The `n` frames heard last, for the visualizations (with their side,
    /// half the left less the right, when `side` is given, for the stereo
    /// displays), followed by the frames written after them, `most_s`
    /// seconds at most: their sample rate, where those heard end and how
    /// many follow.
    pub fn heard_ahead(
        &self,
        n: usize,
        most_s: f32,
        out: &mut Vec<f32>,
        side: Option<&mut Vec<f32>>,
    ) -> Option<(crate::audio::vis::Heard, usize)> {
        self.engine.heard_ahead(n, most_s, out, side)
    }

    /// The frame of the visualization's tap the last segment (a track, a
    /// place sought) starts at.
    pub fn segment_start(&self) -> u64 {
        self.engine.segment_start()
    }

    pub fn duration_ms(&self) -> u64 {
        match self.live_timeline() {
            Some(t) => t.length_ms,
            None => self.engine.duration_ms(),
        }
    }

    /// Closes the files the engine decodes while their tags are written.
    pub fn releaser(&self) -> crate::audio::Releaser {
        self.engine.releaser()
    }

    /// The sound without the equalizer and the enhancer is heard, as loud
    /// as with them; not kept, and ended by a change of the settings.
    pub fn compare(&self) -> bool {
        self.engine.shared.compare.load(Relaxed)
    }

    pub fn set_compare(&self, on: bool) {
        self.engine.shared.compare.store(on, Relaxed);
    }

    /// The limiter's least gain since the last call, for its indicator.
    pub fn take_limited(&self) -> f32 {
        self.engine.take_limited()
    }

    /// What the enhancer does to the sound now, for its curve: none while
    /// nothing plays or the unprocessed sound is heard.
    pub fn enhancer_gains(&self) -> [f32; audio::dsp::enhancer::GAIN_POINTS] {
        if self.status == Status::Playing && !self.compare() {
            self.engine.enhancer_gains()
        } else {
            [0.0; _]
        }
    }

    pub fn set_volume(&mut self, volume: u8) {
        self.volume = volume.min(100);
        if self.volume > 0 {
            self.mute = false;
        }
        self.engine.set_gain(audio::gain_of(self.volume, self.mute));
    }

    pub fn toggle_mute(&mut self) {
        self.mute = !self.mute;
        self.engine.set_gain(audio::gain_of(self.volume, self.mute));
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.queue.repeat = repeat;
        self.refresh_preload();
    }

    pub fn set_shuffle(&mut self, on: bool) {
        self.queue.set_shuffle(on);
        self.refresh_preload();
    }

    /// The playlist changed: tell the engine what comes after the current
    /// entry, if that is not what it holds.
    pub fn refresh_preload(&mut self) {
        if self.status == Status::Stopped || self.live.is_some() {
            return;
        }
        // To stop after this one: nothing to go on to.
        if self.stop_after {
            if self.preloaded.take().is_some() {
                self.engine.send(Cmd::Preload(None));
            }
            return;
        }
        let next = self.queue.after(self.queue.current());
        let entry = next.map(|i| self.queue.entries()[i].clone());
        // Already preloaded. With repeat one the entry preloaded is the
        // current one; once it starts, `preloaded` is cleared and it is
        // preloaded again with a new token.
        match (&entry, self.preloaded) {
            (Some(e), Some((_, id))) if e.id == id => return,
            (None, None) => return,
            _ => {}
        }
        match entry {
            Some(e) => {
                let token = self.token_for(e.id);
                self.preloaded = Some((token, e.id));
                let gain = self.gain_for(&e.path);
                let fade = self.fade_into(&e.path);
                self.engine
                    .send(Cmd::Preload(Some((token, e.path, gain, fade))));
            }
            None => {
                self.preloaded = None;
                self.engine.send(Cmd::Preload(None));
            }
        }
    }

    /// The engine's events.
    pub fn poll(&mut self) -> Changes {
        let mut changes = Changes::default();
        self.queue.place = match self.playing.filter(|_| self.live.is_none()) {
            Some(id) => Some((id, self.position_ms(), self.status == Status::Playing)),
            None => self.resume.map(|(id, ms)| (id, ms, false)),
        };
        // The external input's program paused or played (in its own
        // window, or as it was told): the player follows.
        if self.live.is_some()
            && let Some((playing, _)) = self.sessions.as_ref().and_then(|w| w.state())
            && playing != self.live_seen
        {
            self.live_seen = playing;
            match (playing, self.status) {
                (Some(false), Status::Playing) => {
                    self.engine.send(Cmd::Pause);
                    self.status = Status::Paused;
                }
                (Some(true), Status::Paused) => {
                    self.engine.send(Cmd::Resume);
                    self.status = Status::Playing;
                }
                _ => {}
            }
        }
        // Tracks measured meanwhile: their gains to the engine, for the
        // ones it has open.
        for (path, m) in self.loudness.poll() {
            if !self.dsp.normalize {
                continue;
            }
            let gain = dsp::track_gain(m.lufs, m.peak, self.dsp.limiter_enabled());
            let tokens: Vec<u64> = self
                .tokens
                .keys()
                .copied()
                .filter(|&t| self.path_of_token(t).as_deref() == Some(path.as_path()))
                .collect();
            for token in tokens {
                self.engine.send(Cmd::Gain { id: token, gain });
            }
        }
        for event in self.engine.poll() {
            match event {
                Event::Started { id: token } => {
                    // A track of the play before the last (the engine went
                    // on into it just before it took the Play): not news.
                    if token < self.last_play {
                        continue;
                    }
                    if self.live.is_some() && token == self.live_token {
                        self.live_opening = None;
                        changes.track = true;
                        continue;
                    }
                    let Some(&entry) = self.tokens.get(&token) else {
                        continue;
                    };
                    self.tokens.retain(|&t, _| t >= token);
                    if self.preloaded.is_some_and(|(t, _)| t == token) {
                        self.preloaded = None;
                    }
                    self.playing = Some(entry);
                    if let Some(i) = self.queue.index_of(entry) {
                        self.queue.set_current(Some(i));
                    }
                    if self.status == Status::Stopped {
                        self.status = Status::Playing;
                    }
                    self.failed_in_row = 0;
                    changes.track = true;
                    changes.started = true;
                    self.refresh_preload();
                }
                // The end of a play before the last: the new one starts.
                Event::Ended { id: token } if token != 0 && token < self.last_play => {}
                Event::Ended { .. } => {
                    // Stopped as asked: the next play goes on as usual.
                    self.stop_after = false;
                    self.status = Status::Stopped;
                    self.playing = None;
                    self.preloaded = None;
                    changes.track = true;
                }
                Event::Failed { id: token, message } => {
                    if token == self.live_token
                        && let Some(name) = self.live.take()
                    {
                        log::warn!("cannot play the external input {name}: {message}");
                        // Its program, unheard now, paused as by a stop
                        // (the recording lost while it played).
                        let _ = self.leave_live();
                        self.live_opening = None;
                        self.error = Some(format!("{name}: {message}"));
                        self.live_failed = Some((name, message));
                        self.status = Status::Stopped;
                        changes.track = true;
                        continue;
                    }
                    let Some(&entry) = self.tokens.get(&token) else {
                        continue;
                    };
                    let path = self
                        .queue
                        .index_of(entry)
                        .map(|i| self.queue.entries()[i].path.display().to_string())
                        .unwrap_or_default();
                    log::warn!("cannot play {path}: {message}");
                    self.error = Some(format!("{path}: {message}"));
                    let from = self.queue.index_of(entry);
                    if self.preloaded.is_some_and(|(t, _)| t == token) {
                        // Preload the one after it instead, unless the
                        // whole list failed (its disk gone, round and
                        // round with repeat all).
                        self.preloaded = None;
                        self.failed_in_row += 1;
                        if self.failed_in_row < self.queue.len()
                            && let Some(next) = self.queue.after(from).filter(|&n| Some(n) != from)
                            && let Some(e) = self.queue.entries().get(next).cloned()
                        {
                            let token = self.token_for(e.id);
                            self.preloaded = Some((token, e.id));
                            let gain = self.gain_for(&e.path);
                            let fade = self.fade_into(&e.path);
                            self.engine
                                .send(Cmd::Preload(Some((token, e.path, gain, fade))));
                        }
                        continue;
                    }
                    // A play before the last, or a preload sent again since
                    // (the crossfade changed, stop after): not the track
                    // heard, which goes on.
                    if token < self.last_play
                        || token != self.last_play && self.playing != Some(entry)
                    {
                        continue;
                    }
                    self.failed_in_row += 1;
                    let next = if self.queue.repeat == Repeat::One {
                        None
                    } else {
                        self.queue.after(from)
                    };
                    match next {
                        Some(i) if self.failed_in_row < self.queue.len() => self.play_index(i),
                        _ => {
                            self.status = Status::Stopped;
                            self.playing = None;
                        }
                    }
                    changes.track = true;
                }
            }
        }
        changes
    }

    /// Files renamed or moved (an album prepared): the playlist's entries
    /// and the loudness measured follow them. True when the playlist
    /// changed.
    pub fn moved(&mut self, moved: &[(PathBuf, PathBuf)], now: bool) -> bool {
        self.loudness.moved(moved, now);
        self.queue.moved(moved)
    }

    pub fn finish_loudness_save(&self) {
        self.loudness.finish_save();
    }

    /// How long the external input has been opening, while its sound is
    /// not heard yet.
    pub fn live_opening(&self) -> Option<std::time::Duration> {
        self.live_opening
            .filter(|_| self.live.is_some())
            .map(|t| t.elapsed())
    }

    /// What the program playing into the external input says it plays,
    /// while that plays.
    pub fn live_playing(&self) -> Option<crate::win::sessions::Playing> {
        self.sessions.as_ref()?.playing()
    }

    /// The path heard (or paused), if any.
    pub fn playing_path(&self) -> Option<&PathBuf> {
        let id = self.playing?;
        self.queue
            .index_of(id)
            .map(|i| &self.queue.entries()[i].path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Taking a change of the playlist back plays what the change silenced,
    /// not what was silenced by hand. The files are not there: no sound.
    #[test]
    fn undo_plays_on_only_what_the_change_silenced() {
        let ctx = egui::Context::default();
        let dsp = DspSettings::default();
        let mut p = Player::new(&ctx, 0, true, Repeat::Off, false, String::new(), dsp);
        let paths = |names: &[&str]| -> Vec<PathBuf> {
            names.iter().map(|n| PathBuf::from(format!(r"Z:\none\{n}.mp3"))).collect()
        };
        // "a" heard, as `poll` notes it.
        let heard = |p: &mut Player| {
            p.play_paths(paths(&["a", "b"]), 0);
            let id = p.queue.entries()[0].id;
            p.playing = Some(id);
            p.queue.place = Some((id, 5000, true));
        };
        heard(&mut p);
        p.clear_playlist();
        p.undo_playlist();
        assert_eq!((p.queue.len(), p.status), (2, Status::Playing));
        // Emptied, then Stop pressed.
        heard(&mut p);
        p.clear_playlist();
        p.stop();
        p.undo_playlist();
        assert_eq!((p.queue.len(), p.status), (2, Status::Stopped));
        // An entry taken out while "a" plays, then Stop.
        heard(&mut p);
        p.queue.remove(&[1]);
        p.stop();
        p.undo_playlist();
        assert_eq!((p.queue.len(), p.status), (2, Status::Stopped));
        // Another list played: the old one's track is taken up, not when
        // the new one is paused.
        for (status, then) in [(Status::Playing, Status::Playing), (Status::Paused, Status::Stopped)] {
            heard(&mut p);
            p.play_paths(paths(&["x"]), 0);
            p.playing = Some(p.queue.entries()[0].id);
            p.status = status;
            p.undo_playlist();
            assert_eq!((p.queue.len(), p.status), (2, then));
        }
    }
}
