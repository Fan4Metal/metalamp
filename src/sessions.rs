//! What another program plays, as Windows' media sessions tell it
//! (`GlobalSystemMediaTransportControlsSessionManager`: what the flyout
//! over the volume shows): the title, the artist, the album and the cover,
//! shown in the player while the external input plays. Only read: the
//! program is controlled in its own window (the user's choice). Any
//! program that has a session works: Yandex Music, Spotify, a browser
//! (YouTube, the web players), AIMP, VLC.
//!
//! Which session (`choose`): that of a program playing into the cable
//! (an audio session on the output that plays into the external input,
//! its executable's name against the sessions' app ids), else the one
//! chosen before while it is there, else one playing, else Windows'
//! current one; MetalAMP's own never. Read on a thread of its own
//! ("sessions") every `TICK`: a program's answer is a call into it, which
//! may take its time.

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
}

/// Reads the sessions while it lives.
pub struct Watcher {
    shared: Arc<Mutex<Option<Playing>>>,
    /// Dropped to stop the thread, which is not waited for: a program's
    /// answer may keep it a while.
    _stop: Sender<()>,
}

impl Watcher {
    /// Watches for what plays into the external input `input` (the
    /// recording device's id).
    pub fn start(ctx: egui::Context, input: String) -> Watcher {
        let shared = Arc::new(Mutex::new(None));
        let (stop, stopped) = channel();
        let theirs = Arc::clone(&shared);
        if let Err(e) = std::thread::Builder::new()
            .name("sessions".into())
            .spawn(move || run(&ctx, &input, &theirs, &stopped))
        {
            log::warn!("cannot start the sessions thread: {e}");
        }
        Watcher {
            shared,
            _stop: stop,
        }
    }

    /// Where in its track it is, if the program tells.
    pub fn timeline(&self) -> Option<Timeline> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .timeline
    }

    /// What plays now, if a program tells.
    pub fn playing(&self) -> Option<Playing> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// The thread: every `TICK` the session chosen read, and what it says
/// given when it changed; ends when the watcher is dropped.
fn run(
    ctx: &egui::Context,
    input: &str,
    shared: &Mutex<Option<Playing>>,
    stop: &Receiver<()>,
) {
    let _com = crate::audio::mf::com_init_mta();
    let mut manager: Option<Manager> = None;
    let mut look = Look::default();
    // What was given: the program and its names, and the cover's tries.
    let mut given: Option<(String, String, String, String)> = None;
    let mut cover_tries = 0;
    let mut revision = 0;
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
                let missing = shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_none_or(|p| p.cover.is_none());
                if new {
                    cover_tries = 0;
                }
                let timeline = session.as_ref().and_then(timeline_of);
                if !new
                    && let Some(p) = shared.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                    && p.timeline != timeline
                {
                    p.timeline = timeline;
                    ctx.request_repaint();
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
                        *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(Playing {
                            title,
                            artist,
                            album,
                            cover,
                            revision,
                            timeline,
                        });
                        ctx.request_repaint();
                    }
                    given = Some(key);
                }
            }
            _ => {
                if given.take().is_some() {
                    *shared.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    ctx.request_repaint();
                }
            }
        }
        match stop.recv_timeout(TICK) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    }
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
        crate::covers::thumbnail(&bytes, COVER_SIDE)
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
    /// The executables' names (lower case, without `.exe`) of the
    /// programs playing into the cable, and when they were looked for.
    cable: Vec<String>,
    looked: Option<Instant>,
}

impl Look {
    /// The session to show and its app id (see the module's comment).
    fn choose(&mut self, manager: &Manager, input: &str) -> Result<Option<(Session, String)>> {
        if self.looked.is_none_or(|t| t.elapsed() >= CABLE_EVERY) {
            self.looked = Some(Instant::now());
            self.cable = playing_into(input);
        }
        let mut sessions = Vec::new();
        for session in manager.GetSessions()? {
            let app = session.SourceAppUserModelId()?.to_string();
            if !is_own(&app) {
                sessions.push((session, app));
            }
        }
        let playing = |s: &Session| {
            s.GetPlaybackInfo()
                .and_then(|i| i.PlaybackStatus())
                .is_ok_and(|st| st == Status::Playing)
        };
        let at = sessions
            .iter()
            .position(|(_, app)| self.cable.iter().any(|exe| same_program(app, exe)))
            .or_else(|| {
                sessions
                    .iter()
                    .position(|(_, app)| self.chosen.as_deref() == Some(app))
            })
            .or_else(|| sessions.iter().position(|(s, _)| playing(s)));
        let found = match at {
            Some(i) => Some(sessions.swap_remove(i)),
            None => manager
                .GetCurrentSession()
                .ok()
                .and_then(|s| Some((s.clone(), s.SourceAppUserModelId().ok()?.to_string())))
                .filter(|(_, app)| !is_own(app)),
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

/// The executables' names (lower case, without `.exe`) of the programs
/// with an audio session active on the outputs that play into `input`.
fn playing_into(input: &str) -> Vec<String> {
    let mut names: Vec<String> = crate::audio::capture::outputs_into(input)
        .iter()
        .flat_map(|output| processes_on(output).unwrap_or_default())
        .filter_map(executable)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The processes with an active audio session on the output `id`.
fn processes_on(id: &str) -> Result<Vec<u32>> {
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator,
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
            if control.GetState().is_ok_and(|s| s == AudioSessionStateActive)
                && let Ok(pid) = control.GetProcessId()
                && pid != 0
            {
                out.push(pid);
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
        }
        let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId());
        println!("current: {current:?}");
        let inputs = crate::audio::capture::list_inputs();
        let cable = inputs
            .iter()
            .find(|d| d.name.contains("CABLE Output"))
            .expect("VB-Audio's CABLE Output");
        println!("playing into the cable: {:?}", playing_into(&cable.id));
        let mut look = Look::default();
        let chosen = look.choose(&manager, &cable.id).unwrap().map(|(_, app)| app);
        println!("chosen: {chosen:?}");
    }
}
