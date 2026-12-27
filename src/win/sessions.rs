//! What another program plays, as Windows' media sessions tell it
//! (`GlobalSystemMediaTransportControlsSessionManager`: what the flyout
//! over the volume shows): the title, the artist, the album and the cover,
//! shown in the player while the external input plays, where in the track
//! it is, whether it plays, and the buttons it takes; and the player's
//! buttons sent to it (`Command`: previous, next, play, pause, a seek),
//! when the settings let them (`line_in_control`, `line_in_seek`). Any
//! program that has a session works: Yandex Music, Spotify, a browser
//! (YouTube, the web players), AIMP, VLC.
//!
//! Which session (`choose`, `pick`): that of a program on the cable (an
//! audio session, playing or paused, on the output that plays into the
//! external input, its executable's name against the sessions' app ids);
//! else, only while a program not known by its name is on the cable
//! (Firefox), one not known by name either; never one of a program known
//! to play elsewhere (the browser playing elsewhere was shown and
//! controlled once Yandex Music was closed). An input that no output
//! plays into (a line in, Stereo Mix) shows the one chosen before, one
//! playing, or Windows' current one. MetalAMP's own never. Read on a thread of its own
//! ("sessions") every `TICK`, and at once after a command: a program's
//! answer is a call into it, which may take its time.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{
    Buffer, DataReader, IRandomAccessStreamReference, InputStreamOptions,
};
use windows::core::Result;

/// How often the sessions are read.
const TICK: Duration = Duration::from_millis(500);

/// How often the programs playing into the cable are looked for.
const CABLE_EVERY: Duration = Duration::from_secs(2);

/// The cover's largest side, in pixels: the mini player's is the largest
/// shown.
const COVER_SIDE: u32 = 512;

/// The most of a cover read.
const COVER_MOST: u32 = 16 << 20;

/// How many times a cover not given yet is asked for again (a program may
/// give its title first and its cover a moment later).
const COVER_TRIES: u32 = 10;

/// How long a place sought, a play or a pause is shown while the program
/// still tells what it left (it tells the new one a moment after).
const COMMAND_WAIT: Duration = Duration::from_secs(2);

/// What plays, as its program tells it.
#[derive(Clone, Default)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Its cover, at most `COVER_SIDE` pixels a side.
    pub cover: Option<Arc<egui::ColorImage>>,
    /// Changes with what is shown (the title, the cover), so a texture is
    /// made once for each.
    pub revision: u64,
    /// Where in the track it is and how long it is, when the program
    /// tells.
    pub timeline: Option<Timeline>,
    /// Whether it plays (else paused or stopped); none when it does not
    /// tell.
    pub playing: Option<bool>,
    /// The buttons it takes.
    pub controls: Controls,
}

/// The buttons a program takes from other programs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub previous: bool,
    pub next: bool,
    /// Play and pause (either, or the two in one).
    pub pause: bool,
    /// A place in the track.
    pub seek: bool,
}

/// What the player asks of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    Next,
    Play,
    Pause,
    /// To this time of the track (ms).
    Seek(u64),
}

/// A track's place as its program told it: programs tell it when it
/// changes (a new track, a seek, a pause; Yandex Music's was 20 s old
/// while it played), and the time since is added while it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub position_ms: u64,
    pub length_ms: u64,
    /// When the position was told.
    pub told: Instant,
    pub playing: bool,
    /// The track's start in the program's time (100 ns): a seek is told
    /// from it.
    pub start: i64,
}

impl Timeline {
    /// The position now.
    pub fn now_ms(&self) -> u64 {
        let gone = if self.playing {
            self.told.elapsed().as_millis() as u64
        } else {
            0
        };
        (self.position_ms + gone).min(self.length_ms)
    }

    /// Whether `a` and `b` tell the same: `told` is worked out anew at
    /// each read (`timeline_of`: the time since the program told it, from
    /// now), so it differs by a little each time.
    fn same(a: Option<Timeline>, b: Option<Timeline>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                let apart = if a.told > b.told { a.told - b.told } else { b.told - a.told };
                (a.position_ms, a.length_ms, a.playing, a.start)
                    == (b.position_ms, b.length_ms, b.playing, b.start)
                    && apart < Duration::from_millis(50)
            }
            _ => false,
        }
    }
}

/// Reads the sessions while it lives, and sends them the commands.
pub struct Watcher {
    shared: Arc<Mutex<Option<Playing>>>,
    /// Dropped to stop the thread, which is not waited for (a program's
    /// answer may keep it a while); the commands sent before are still
    /// sent (a pause as the external input stops).
    commands: Sender<Command>,
    /// Hangs up when the thread ends (`finish`).
    done: Receiver<()>,
}

impl Watcher {
    /// Watches for what plays into the external input `input` (the
    /// recording device's id).
    pub fn start(ctx: egui::Context, input: String) -> Watcher {
        let shared = Arc::new(Mutex::new(None));
        let (commands, taken) = channel();
        let (ending, done) = channel::<()>();
        let theirs = Arc::clone(&shared);
        if let Err(e) = std::thread::Builder::new()
            .name("sessions".into())
            .spawn(move || {
                let _ending = ending;
                run(&ctx, &input, &theirs, &taken);
            })
        {
            log::warn!("cannot start the sessions thread: {e}");
        }
        Watcher {
            shared,
            commands,
            done,
        }
    }

    /// Stops the thread and waits at most `wait` for it to end, so the
    /// commands sent before reach the program before the process ends.
    pub fn finish(self, wait: Duration) {
        let Watcher { commands, done, .. } = self;
        drop(commands);
        let _ = done.recv_timeout(wait);
    }

    /// Where in its track it is, if the program tells.
    pub fn timeline(&self) -> Option<Timeline> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .timeline
    }

    /// Whether it plays and the buttons it takes, if a program tells.
    pub fn state(&self) -> Option<(Option<bool>, Controls)> {
        let p = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        p.as_ref().map(|p| (p.playing, p.controls))
    }

    /// What plays now, if a program tells.
    pub fn playing(&self) -> Option<Playing> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The program asked to do `command` (if it takes it: `Controls`).
    pub fn send(&self, command: Command) {
        log::debug!("media session: {command:?}");
        let _ = self.commands.send(command);
    }
}

/// The thread: every `TICK` (and at once after a command) the session
/// chosen read, and what it says given when it changed; ends when the
/// watcher is dropped, after the commands sent before.
fn run(
    ctx: &egui::Context,
    input: &str,
    shared: &Mutex<Option<Playing>>,
    commands: &Receiver<Command>,
) {
    let _com = crate::audio::mf::com_init_mta();
    let mut manager: Option<Manager> = None;
    let mut look = Look::default();
    // What was given: the program and its names, and the cover's tries.
    let mut given: Option<(String, String, String, String)> = None;
    let mut cover_tries = 0;
    let mut revision = 0;
    // The session read last, which the commands go to.
    let mut current: Option<Session> = None;
    // When a place was sought (`COMMAND_WAIT`).
    let mut sought: Option<Instant> = None;
    // A play (true) or a pause taken, and when (`COMMAND_WAIT`).
    let mut commanded: Option<(bool, Instant)> = None;
    let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if manager.is_none() {
            manager = Manager::RequestAsync()
                .and_then(|op| op.join())
                .map_err(|e| log::debug!("media sessions: {e}"))
                .ok();
        }
        let found = manager
            .as_ref()
            .and_then(|m| look.choose(m, input).ok().flatten())
            .and_then(|(session, app)| read(&session).ok().map(|r| (session, app, r)));
        let (session, found) = match found {
            Some((session, app, r)) => (Some(session), Some((app, r))),
            None => (None, None),
        };
        match found {
            Some((app, (title, artist, album, thumbnail))) if !title.trim().is_empty() => {
                let key = (app.clone(), title.clone(), artist.clone(), album.clone());
                let new = given.as_ref() != Some(&key);
                let missing = lock().as_ref().is_none_or(|p| p.cover.is_none());
                if new {
                    cover_tries = 0;
                    sought = None;
                    commanded = None;
                }
                let (mut playing, controls) = session.as_ref().map_or((None, Controls::default()), state_of);
                let mut timeline = session.as_ref().and_then(timeline_of);
                // A play or a pause just taken, while the program still
                // tells the state it left: what was shown stays (else the
                // player would follow the old state back, and then the
                // new one again).
                if held(&mut commanded, playing)
                    && let Some((was, line)) = lock().as_ref().map(|p| (p.playing, p.timeline))
                {
                    playing = was;
                    timeline = line;
                }
                // A place just sought, while the program still tells the
                // one it left.
                if let Some(at) = sought.filter(|at| at.elapsed() < COMMAND_WAIT)
                    && timeline.is_some_and(|t| t.told < at)
                    && let Some(p) = lock().as_ref()
                {
                    timeline = p.timeline;
                }
                if !new && let Some(p) = lock().as_mut() {
                    let changed = (p.playing, p.controls) != (playing, controls)
                        || !Timeline::same(p.timeline, timeline);
                    p.timeline = timeline;
                    p.playing = playing;
                    p.controls = controls;
                    if changed {
                        ctx.request_repaint();
                    }
                }
                if new || (missing && cover_tries < COVER_TRIES) {
                    cover_tries += 1;
                    let cover = thumbnail.as_ref().and_then(cover_of).map(Arc::new);
                    if new || cover.is_some() {
                        revision += 1;
                        log::debug!(
                            "media session {app}: {artist} - {title}{}",
                            if cover.is_some() { ", a cover" } else { "" }
                        );
                        *lock() = Some(Playing {
                            title,
                            artist,
                            album,
                            cover,
                            revision,
                            timeline,
                            playing,
                            controls,
                        });
                        ctx.request_repaint();
                    }
                    given = Some(key);
                }
            }
            _ => {
                if given.take().is_some() {
                    *lock() = None;
                    ctx.request_repaint();
                }
            }
        }
        current = session.or(current.filter(|_| given.is_some()));
        // The next turn: a command, or the tick.
        match commands.recv_timeout(TICK) {
            Ok(command) => {
                let Some(session) = &current else { continue };
                // The track's start for a seek, the lock let go before
                // the program is called (and taken again after it).
                let start = lock().as_ref().and_then(|p| p.timeline).map_or(0, |t| t.start);
                match obey(session, command, start) {
                    Ok(true) => {
                        // Shown at once, before the program tells it.
                        if let Some(p) = lock().as_mut() {
                            told_ahead(p, command);
                            ctx.request_repaint();
                        }
                        match command {
                            Command::Seek(_) => sought = Some(Instant::now()),
                            Command::Play => commanded = Some((true, Instant::now())),
                            Command::Pause => commanded = Some((false, Instant::now())),
                            Command::Previous | Command::Next => {}
                        }
                    }
                    Ok(false) => log::debug!("media session: {command:?} not taken"),
                    Err(e) => log::debug!("media session: {command:?}: {e}"),
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// `command` sent to `session` (a seek is told from the track's `start`,
/// in its time); whether it took it.
fn obey(session: &Session, command: Command, start: i64) -> Result<bool> {
    let op = match command {
        Command::Previous => session.TrySkipPreviousAsync()?,
        Command::Next => session.TrySkipNextAsync()?,
        Command::Play => session.TryPlayAsync()?,
        Command::Pause => session.TryPauseAsync()?,
        Command::Seek(ms) => session.TryChangePlaybackPositionAsync(start + ms as i64 * 10_000)?,
    };
    op.join()
}

/// What `command`, taken, makes of what is shown, before the program
/// tells it: playing or paused, the place sought.
fn told_ahead(p: &mut Playing, command: Command) {
    let now = Instant::now();
    let playing = match command {
        Command::Play => true,
        Command::Pause => false,
        Command::Seek(ms) => {
            if let Some(t) = &mut p.timeline {
                t.position_ms = ms.min(t.length_ms);
                t.told = now;
            }
            return;
        }
        Command::Previous | Command::Next => return,
    };
    p.playing = Some(playing);
    if let Some(t) = &mut p.timeline {
        t.position_ms = t.now_ms();
        t.told = now;
        t.playing = playing;
    }
}

/// Whether what is shown of a play or a pause `commanded` stays over what
/// the program tells (`told`): until it tells the same, for at most
/// `COMMAND_WAIT`; then the command is forgotten.
fn held(commanded: &mut Option<(bool, Instant)>, told: Option<bool>) -> bool {
    let Some((wanted, at)) = *commanded else {
        return false;
    };
    if told == Some(wanted) || at.elapsed() >= COMMAND_WAIT {
        *commanded = None;
        return false;
    }
    true
}

/// Whether `session` plays (none when it does not tell) and the buttons
/// it takes.
fn state_of(session: &Session) -> (Option<bool>, Controls) {
    let Ok(info) = session.GetPlaybackInfo() else {
        return (None, Controls::default());
    };
    let playing = match info.PlaybackStatus() {
        Ok(Status::Playing) => Some(true),
        Ok(Status::Paused | Status::Stopped) => Some(false),
        _ => None,
    };
    let controls = info.Controls().map_or(Controls::default(), |c| {
        let on = |r: Result<bool>| r.unwrap_or(false);
        Controls {
            previous: on(c.IsPreviousEnabled()),
            next: on(c.IsNextEnabled()),
            pause: on(c.IsPlayPauseToggleEnabled())
                || on(c.IsPauseEnabled())
                || on(c.IsPlayEnabled()),
            seek: on(c.IsPlaybackPositionEnabled()),
        }
    });
    (playing, controls)
}

/// The title, the artist, the album and the cover's reference of what
/// `session` plays.
fn read(
    session: &Session,
) -> Result<(String, String, String, Option<IRandomAccessStreamReference>)> {
    let p = session.TryGetMediaPropertiesAsync()?.join()?;
    let text = |r: Result<windows::core::HSTRING>| r.map(|s| s.to_string()).unwrap_or_default();
    Ok((
        text(p.Title()),
        text(p.Artist()),
        text(p.AlbumTitle()),
        p.Thumbnail().ok(),
    ))
}

/// Where in its track `session` is, when it tells (a length).
fn timeline_of(session: &Session) -> Option<Timeline> {
    let t = session.GetTimelineProperties().ok()?;
    let start = t.StartTime().ok()?.Duration;
    let end = t.EndTime().ok()?.Duration;
    let position = t.Position().ok()?.Duration;
    if end <= start {
        return None;
    }
    let ms = |d: i64| (d.max(0) / 10_000) as u64;
    // Told at a time of Windows' (100 ns since 1601, UTC): how long ago.
    let ago = t.LastUpdatedTime().ok().map_or(0, |d| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |n| (n.as_nanos() / 100) as i64 + UNIX_IN_WINDOWS);
        now.saturating_sub(d.UniversalTime).max(0)
    });
    let told = Instant::now()
        .checked_sub(Duration::from_nanos(ago as u64 * 100))
        .unwrap_or_else(Instant::now);
    let playing = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|s| s == Status::Playing);
    Some(Timeline {
        position_ms: ms(position - start),
        length_ms: ms(end - start),
        told,
        playing,
        start,
    })
}

/// 1970-01-01 in Windows' time: 100 ns since 1601.
const UNIX_IN_WINDOWS: i64 = 116_444_736_000_000_000;

/// The cover a session gives, decoded (a JPEG or PNG; a program's bytes,
/// under `guard::catch` as a file's).
fn cover_of(thumbnail: &IRandomAccessStreamReference) -> Option<egui::ColorImage> {
    let bytes = cover_bytes(thumbnail)
        .map_err(|e| log::debug!("media session's cover: {e}"))
        .ok()?;
    crate::guard::catch(std::path::Path::new("a media session's cover"), || {
        crate::library::covers::thumbnail(&bytes, COVER_SIDE)
    })
    .flatten()
}

fn cover_bytes(thumbnail: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let stream = thumbnail.OpenReadAsync()?.join()?;
    let size = u32::try_from(stream.Size()?).unwrap_or(u32::MAX).min(COVER_MOST);
    let buffer = Buffer::Create(size)?;
    let read = stream
        .ReadAsync(&buffer, size, InputStreamOptions::None)?
        .join()?;
    let mut bytes = vec![0u8; read.Length()? as usize];
    DataReader::FromBuffer(&read)?.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// What `choose` keeps between its turns.
#[derive(Default)]
struct Look {
    /// The app id chosen last.
    chosen: Option<String>,
    /// The programs with an audio session on the outputs (`heard`), and
    /// when they were looked for.
    heard: Heard,
    looked: Option<Instant>,
}

/// The programs with an audio session on the outputs (`heard`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Heard {
    /// An output plays into the external input (a virtual cable's other
    /// end). Else the input is a device of its own (a sound card's line
    /// in, Stereo Mix, a cable not known as one): what goes into it is not
    /// known.
    cable: bool,
    /// Those on the cable, each once (active if any of its sessions is).
    on: Vec<OnCable>,
    /// The executables' names of those on the other outputs only.
    elsewhere: Vec<String>,
}

impl Heard {
    /// Whether the app id `app` is a program on the cable by its name
    /// (an active one only: `active`).
    fn on_cable(&self, app: &str, active: bool) -> bool {
        self.on
            .iter()
            .any(|c| (c.active || !active) && same_program(app, &c.exe))
    }

    /// Whether the app id `app` is no program's by its name, on the cable
    /// or elsewhere (Firefox's is a number).
    fn unknown(&self, app: &str) -> bool {
        !self.on_cable(app, false) && !self.elsewhere.iter().any(|e| same_program(app, e))
    }

    /// Whether a program on the cable (an active one only: `active`) has
    /// no session among `apps` by its name: its may be one not known by
    /// name.
    fn nameless(&self, apps: &[String], active: bool) -> bool {
        self.on.iter().any(|c| {
            (c.active || !active) && !apps.iter().any(|a| same_program(a, &c.exe))
        })
    }
}

/// A program with an audio session on the output that plays into the
/// external input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OnCable {
    /// Its executable's name, lower case, without `.exe`.
    exe: String,
    /// Its sound goes there now (else paused: the session stays while the
    /// program does).
    active: bool,
}

/// Which session to show (`Look::choose`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    /// This one of those listed.
    At(usize),
    /// Windows' current one.
    Current,
    None,
}

/// Which of the sessions (their app ids `apps`; `playing`: whether the
/// one at an index plays, asked only when needed, a call into its
/// program) to show for what is `heard`, `chosen` the app id shown last.
///
/// Without a cable known: the one chosen before, one playing, or Windows'
/// current one. With one: a program heard on the cable by its name (the
/// one chosen before first); else, while sound goes into the cable from a
/// program not known by name (Firefox's app id is a number), a session
/// not known by name either, chosen before or playing, else one paused on
/// the cable, else Windows' current one if it is not known by name
/// either (`choose`); else, nothing heard, a program paused on the cable
/// (the one chosen before first, so Play goes on with it), or the one not
/// known by name chosen before while such a program is on the cable
/// (Firefox paused from the player); else none. Never a program known
/// elsewhere: it would be shown, and controlled, while it is not heard
/// (it was, Yandex Music closed or set back to the speakers).
fn pick(apps: &[String], playing: impl Fn(usize) -> bool, heard: &Heard, chosen: Option<&str>) -> Pick {
    let chosen = apps.iter().position(|a| chosen == Some(a.as_str()));
    let any_playing =
        |ok: &dyn Fn(&str) -> bool| (0..apps.len()).find(|&i| ok(&apps[i]) && playing(i));
    if !heard.cable {
        return chosen
            .or_else(|| any_playing(&|_| true))
            .map_or(Pick::Current, Pick::At);
    }
    // The one chosen before if it is `ok`, else the first that is.
    let first = |ok: &dyn Fn(&str) -> bool| {
        chosen
            .filter(|&i| ok(&apps[i]))
            .or_else(|| apps.iter().position(|a| ok(a)))
    };
    let heard_there = |a: &str| heard.on_cable(a, true);
    let there = |a: &str| heard.on_cable(a, false);
    let unknown = |a: &str| heard.unknown(a);
    if let Some(i) = first(&heard_there) {
        return Pick::At(i);
    }
    if heard.nameless(apps, true) {
        return chosen
            .filter(|&i| unknown(&apps[i]))
            .or_else(|| any_playing(&unknown))
            .or_else(|| first(&there))
            .map_or(Pick::Current, Pick::At);
    }
    let nameless_paused = heard.nameless(apps, false);
    chosen
        .filter(|&i| there(&apps[i]) || nameless_paused && unknown(&apps[i]))
        .or_else(|| first(&there))
        .map_or(Pick::None, Pick::At)
}

impl Look {
    /// The session to show and its app id (see the module's comment).
    fn choose(&mut self, manager: &Manager, input: &str) -> Result<Option<(Session, String)>> {
        if self.looked.is_none_or(|t| t.elapsed() >= CABLE_EVERY) {
            self.looked = Some(Instant::now());
            self.heard = heard(input);
        }
        let mut sessions = Vec::new();
        for session in manager.GetSessions()? {
            // One that does not tell (closing, say) is passed over, not the
            // others with it.
            let Ok(app) = session.SourceAppUserModelId().map(|a| a.to_string()) else {
                continue;
            };
            if !is_own(&app) {
                sessions.push((session, app));
            }
        }
        let playing = |i: usize| {
            sessions[i]
                .0
                .GetPlaybackInfo()
                .and_then(|i| i.PlaybackStatus())
                .is_ok_and(|st| st == Status::Playing)
        };
        let apps: Vec<String> = sessions.iter().map(|(_, app)| app.clone()).collect();
        let heard = &self.heard;
        let found = match pick(&apps, playing, heard, self.chosen.as_deref()) {
            Pick::At(i) => Some(sessions.swap_remove(i)),
            Pick::Current => manager
                .GetCurrentSession()
                .ok()
                .and_then(|s| Some((s.clone(), s.SourceAppUserModelId().ok()?.to_string())))
                .filter(|(_, app)| !is_own(app) && (!heard.cable || heard.unknown(app))),
            Pick::None => None,
        };
        self.chosen = found.as_ref().map(|(_, app)| app.clone());
        Ok(found)
    }
}

/// MetalAMP's own session (its window's media controls).
fn is_own(app: &str) -> bool {
    app.to_lowercase().contains("metalamp")
}

/// Whether the app id `app` is the program whose executable is `exe`
/// (lower case, without `.exe`): one in the other, letters and digits
/// only ("Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"
/// for `spotify`; "Chrome" for `chrome`).
fn same_program(app: &str, exe: &str) -> bool {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (app, exe) = (plain(app), plain(exe));
    exe.chars().count() >= 3 && app.contains(&exe)
        || app.chars().count() >= 3 && exe.contains(&app)
}

/// The programs with an audio session on the outputs, active or paused
/// (inactive; not one that has ended): those on the outputs that play
/// into `input`, and the others.
fn heard(input: &str) -> Heard {
    let mut heard = Heard::default();
    let mut others = Vec::new();
    for (output, into) in crate::audio::capture::outputs_into(input) {
        heard.cable |= into;
        for (pid, active) in processes_on(&output).unwrap_or_default() {
            let Some(exe) = executable(pid) else { continue };
            if into {
                heard.on.push(OnCable { exe, active });
            } else {
                others.push(exe);
            }
        }
    }
    // One program may have several sessions: active if any is.
    heard.on.sort_by(|a, b| a.exe.cmp(&b.exe).then(b.active.cmp(&a.active)));
    heard.on.dedup_by(|a, b| a.exe == b.exe);
    others.sort();
    others.dedup();
    others.retain(|exe| !heard.on.iter().any(|c| c.exe == *exe));
    heard.elsewhere = others;
    heard
}

/// The processes with an audio session on the output `id` that has not
/// ended, and whether it is active.
fn processes_on(id: &str) -> Result<Vec<(u32, bool)>> {
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
        IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::core::Interface;
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDevice(&windows::core::HSTRING::from(id))?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let all = manager.GetSessionEnumerator()?;
        let mut out = Vec::new();
        for i in 0..all.GetCount()? {
            let Ok(control) = all.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else {
                continue;
            };
            let Ok(state) = control.GetState() else { continue };
            if state != AudioSessionStateExpired
                && let Ok(pid) = control.GetProcessId()
                && pid != 0
            {
                out.push((pid, state == AudioSessionStateActive));
            }
        }
        Ok(out)
    }
}

/// The name of the process `pid`'s executable, lower case, without
/// `.exe`.
fn executable(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        named.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let stem = std::path::Path::new(&path).file_stem()?.to_string_lossy().to_lowercase();
        Some(stem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_known_by_their_app_ids() {
        assert!(same_program("Spotify.exe", "spotify"));
        assert!(same_program("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"));
        assert!(same_program("Chrome", "chrome"));
        assert!(same_program("Яндекс Музыка", "яндекс музыка"));
        assert!(!same_program("Chrome", "firefox"));
        // Too short to tell.
        assert!(!same_program("ab", "abc"));
        assert!(is_own("C:\\Program Files\\MetalAMP\\metalamp.exe"));
    }

    /// The position told goes on while the track plays, not past its end,
    /// and stands while it is paused.
    #[test]
    fn a_timeline_goes_on_while_playing() {
        let told = Instant::now() - Duration::from_secs(20);
        let playing = Timeline {
            position_ms: 227_073,
            length_ms: 252_215,
            told,
            playing: true,
            start: 0,
        };
        let now = playing.now_ms();
        assert!((247_073..=247_573).contains(&now), "{now}");
        let near_end = Timeline {
            position_ms: 250_000,
            ..playing
        };
        assert_eq!(near_end.now_ms(), 252_215);
        let paused = Timeline {
            playing: false,
            ..playing
        };
        assert_eq!(paused.now_ms(), 227_073);
        // Read again a moment later: the same, though `told` moved a bit.
        let again = Timeline {
            told: told + Duration::from_millis(3),
            ..playing
        };
        assert!(Timeline::same(Some(playing), Some(again)));
        assert!(Timeline::same(None, None));
        assert!(!Timeline::same(Some(playing), Some(paused)));
        assert!(!Timeline::same(Some(playing), None));
        let told_anew = Timeline {
            told: told + Duration::from_secs(1),
            ..playing
        };
        assert!(!Timeline::same(Some(playing), Some(told_anew)));
    }

    /// The session shown is that of a program on the cable, paused too;
    /// another only while a program not known by name is on the cable, and
    /// never one of a program known elsewhere (Yandex Music closed: the
    /// browser playing elsewhere was shown and controlled). An input no
    /// output plays into shows the one chosen before or one playing.
    #[test]
    fn the_session_shown_is_the_cables() {
        let heard = |on: &[(&str, bool)], elsewhere: &[&str]| Heard {
            cable: true,
            on: on
                .iter()
                .map(|&(exe, active)| OnCable {
                    exe: exe.into(),
                    active,
                })
                .collect(),
            elsewhere: elsewhere.iter().map(|e| e.to_string()).collect(),
        };
        let apps = vec![
            "Chrome".to_owned(),
            "Яндекс Музыка.exe".to_owned(),
            "308046B0AF4A39CB".to_owned(),
        ];
        let only = |playing: &'static [usize]| move |i: usize| playing.contains(&i);
        let yandex = Some("Яндекс Музыка.exe");
        let firefox = Some("308046B0AF4A39CB");
        // Yandex Music on the cable, paused, a browser playing elsewhere.
        let paused = heard(&[("яндекс музыка", false)], &["chrome"]);
        assert_eq!(pick(&apps, only(&[0]), &paused, None), Pick::At(1));
        // Active before paused: a program heard goes first, without asking
        // the others whether they play (a call into each).
        let both = heard(&[("яндекс музыка", false), ("chrome", true)], &[]);
        assert_eq!(pick(&apps, |_| unreachable!(), &both, None), Pick::At(0));
        // Yandex Music closed: nothing on the cable, nothing shown.
        let closed = heard(&[], &["chrome"]);
        assert_eq!(pick(&apps, only(&[0]), &closed, yandex), Pick::None);
        // Firefox (its app id a number) paused on the cable: the one shown
        // before stays, so Play goes to it; none if none was.
        let firefox_paused = heard(&[("firefox", false)], &["chrome"]);
        assert_eq!(pick(&apps, only(&[0]), &firefox_paused, firefox), Pick::At(2));
        assert_eq!(pick(&apps, only(&[0]), &firefox_paused, None), Pick::None);
        // Firefox playing into the cable: the one chosen before, else one
        // playing, not the browser known to play elsewhere.
        let firefox_on = heard(&[("firefox", true)], &["chrome"]);
        assert_eq!(pick(&apps, only(&[0]), &firefox_on, firefox), Pick::At(2));
        assert_eq!(pick(&apps, only(&[0, 2]), &firefox_on, None), Pick::At(2));
        // ...nor Yandex Music, shown before and set back to the speakers.
        let yandex_away = heard(&[("firefox", true)], &["яндекс музыка"]);
        assert_eq!(pick(&apps, only(&[1, 2]), &yandex_away, yandex), Pick::At(2));
        // ...nor Yandex Music paused on the cable while Firefox is heard.
        let firefox_heard = heard(&[("firefox", true), ("яндекс музыка", false)], &[]);
        assert_eq!(pick(&apps, only(&[2]), &firefox_heard, yandex), Pick::At(2));
        // A program without a session heard (a game's sound), Yandex Music
        // paused: Yandex Music, not the browser elsewhere.
        let game = heard(&[("game", true), ("яндекс музыка", false)], &["chrome"]);
        assert_eq!(pick(&apps, only(&[0]), &game, None), Pick::At(1));
        // Nothing else to show: Windows' current one (`choose` takes it
        // only when it is not known by name either).
        let other = vec!["Other".to_owned()];
        assert_eq!(pick(&other, only(&[]), &firefox_on, None), Pick::Current);
        // An input no output plays into (Stereo Mix): the one chosen
        // before, else one playing, else Windows' current one.
        let line_in = Heard::default();
        assert_eq!(pick(&apps, only(&[0]), &line_in, firefox), Pick::At(2));
        assert_eq!(pick(&apps, only(&[1]), &line_in, None), Pick::At(1));
        assert_eq!(pick(&apps, only(&[]), &line_in, None), Pick::Current);
    }

    /// A command taken is shown before the program tells it: a pause stops
    /// the time where it is, a seek goes to the place (not past the end).
    #[test]
    fn a_command_is_shown_at_once() {
        let mut p = Playing {
            playing: Some(true),
            timeline: Some(Timeline {
                position_ms: 10_000,
                length_ms: 200_000,
                told: Instant::now() - Duration::from_secs(5),
                playing: true,
                start: 0,
            }),
            ..Default::default()
        };
        told_ahead(&mut p, Command::Pause);
        assert_eq!(p.playing, Some(false));
        let t = p.timeline.unwrap();
        assert!(!t.playing);
        assert!((15_000..15_500).contains(&t.now_ms()), "{}", t.now_ms());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(p.timeline.unwrap().now_ms(), t.now_ms());
        told_ahead(&mut p, Command::Seek(300_000));
        assert_eq!(p.timeline.unwrap().now_ms(), 200_000);
        told_ahead(&mut p, Command::Seek(60_000));
        assert_eq!(p.timeline.unwrap().now_ms(), 60_000);
        told_ahead(&mut p, Command::Next);
        assert_eq!(p.playing, Some(false));
    }

    /// A pause taken is shown over the program's "playing" it still tells,
    /// until it tells "paused" or `COMMAND_WAIT` is over.
    #[test]
    fn a_command_is_held_until_the_program_tells_it() {
        let mut commanded = None;
        assert!(!held(&mut commanded, Some(true)));
        commanded = Some((false, Instant::now()));
        assert!(held(&mut commanded, Some(true)));
        assert!(held(&mut commanded, None));
        assert!(!held(&mut commanded, Some(false)));
        assert_eq!(commanded, None);
        commanded = Some((true, Instant::now() - COMMAND_WAIT));
        assert!(!held(&mut commanded, Some(false)));
        assert_eq!(commanded, None);
    }

    /// `cargo test media_session_obeys -- --ignored --nocapture`: the
    /// program playing into VB-Audio's cable (Yandex Music, playing) told,
    /// through a `Watcher` as the player does: a pause, a play, a seek to
    /// 0:30, the next track and back; each checked as it then tells it.
    /// It changes what the user hears: ask first.
    #[test]
    #[ignore = "controls the user's program"]
    fn media_session_obeys() {
        let inputs = crate::audio::capture::list_inputs();
        let cable = inputs
            .iter()
            .find(|d| d.name.contains("CABLE Output"))
            .expect("VB-Audio's CABLE Output");
        let watcher = Watcher::start(egui::Context::default(), cable.id.clone());
        let wait = |secs: u64| std::thread::sleep(Duration::from_millis(secs * 1000));
        let mut first = None;
        for turn in 0..40 {
            first = watcher.playing().filter(|p| p.playing == Some(true));
            if first.is_some() {
                break;
            }
            // Paused (by a run cut short): played.
            if turn == 8 && watcher.state().is_some_and(|(playing, _)| playing == Some(false)) {
                watcher.send(Command::Play);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let first = first.expect("a program playing into the cable");
        println!("{} - {}: {:?}", first.artist, first.title, first.controls);
        watcher.send(Command::Pause);
        wait(2);
        assert_eq!(watcher.state().unwrap().0, Some(false), "paused");
        watcher.send(Command::Play);
        wait(2);
        assert_eq!(watcher.state().unwrap().0, Some(true), "playing");
        watcher.send(Command::Seek(30_000));
        wait(3);
        let at = watcher.timeline().unwrap().now_ms();
        println!("sought to 0:30: at {at} ms");
        assert!((30_000..36_000).contains(&at), "{at}");
        watcher.send(Command::Next);
        wait(3);
        let next = watcher.playing().unwrap();
        println!("next: {} - {}", next.artist, next.title);
        assert_ne!(next.title, first.title);
        watcher.send(Command::Previous);
        wait(3);
        let back = watcher.playing().unwrap();
        println!("previous: {} - {}", back.artist, back.title);
        assert_eq!(back.title, first.title);
    }

    /// `cargo test media_sessions_now -- --ignored --nocapture`: the media
    /// sessions Windows knows, what each plays, the programs playing into
    /// VB-Audio's cable and the session chosen for it.
    #[test]
    #[ignore]
    fn media_sessions_now() {
        let _com = crate::audio::mf::com_init_mta();
        let manager = Manager::RequestAsync().unwrap().join().unwrap();
        for session in manager.GetSessions().unwrap() {
            let app = session.SourceAppUserModelId().unwrap().to_string();
            let status = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus());
            let (title, artist, album, thumbnail) = read(&session).unwrap();
            let cover = thumbnail.as_ref().and_then(cover_of).map(|c| c.size);
            println!("{app}: {status:?} {artist} - {title} ({album}), cover {cover:?}");
            // The timeline, in 100 ns; when it was told, against now.
            if let Ok(t) = session.GetTimelineProperties() {
                let ms = |r: Result<windows::Foundation::TimeSpan>| r.map_or(-1, |s| s.Duration / 10_000);
                let told = t.LastUpdatedTime().map_or(0, |d| d.UniversalTime);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos() as i64 / 100 + UNIX_IN_WINDOWS);
                println!(
                    "  timeline: start {} ms, end {} ms, position {} ms, told {} ms ago",
                    ms(t.StartTime()),
                    ms(t.EndTime()),
                    ms(t.Position()),
                    (now - told) / 10_000
                );
            }
            let read = timeline_of(&session).map(|t| (t.now_ms(), t.length_ms, t.playing));
            println!("  as shown: (now ms, length ms, playing) {read:?}");
            // The buttons it takes.
            if let Ok(c) = session.GetPlaybackInfo().and_then(|i| i.Controls()) {
                let on = |r: Result<bool>| r.unwrap_or(false);
                println!(
                    "  controls: play {}, pause {}, play/pause {}, next {}, previous {}, position {}",
                    on(c.IsPlayEnabled()),
                    on(c.IsPauseEnabled()),
                    on(c.IsPlayPauseToggleEnabled()),
                    on(c.IsNextEnabled()),
                    on(c.IsPreviousEnabled()),
                    on(c.IsPlaybackPositionEnabled()),
                );
            }
        }
        let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId());
        println!("current: {current:?}");
        let inputs = crate::audio::capture::list_inputs();
        let cable = inputs
            .iter()
            .find(|d| d.name.contains("CABLE Output"))
            .expect("VB-Audio's CABLE Output");
        println!("heard: {:?}", heard(&cable.id));
        let mut look = Look::default();
        let chosen = look.choose(&manager, &cable.id).unwrap().map(|(_, app)| app);
        println!("chosen: {chosen:?}");
    }
}
