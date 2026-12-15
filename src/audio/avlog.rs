//! A log of when the device plays what, for measuring how far the picture
//! lags the sound (`METALAMP_AV_LOG=<file>`, `tools/av_sync.py`): the
//! device's position with the system's clock at each step of the audio
//! thread (`pos <frames> <qpc in 100 ns> <rate>`, `IAudioClock::GetPosition`)
//! and each click in the sound written (`click <frame>`: a frame over
//! `CLICK` after at least `QUIET` silent ones), both in the device's count
//! of frames. Off unless the variable is set: then one look at a static.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};

/// A click: a frame this loud after `QUIET` frames under `SILENT`.
pub const CLICK: f32 = 0.02;
pub const SILENT: f32 = 0.002;
pub const QUIET: u32 = 2400;

static LOG: OnceLock<Option<Mutex<BufWriter<File>>>> = OnceLock::new();

fn log() -> Option<&'static Mutex<BufWriter<File>>> {
    LOG.get_or_init(|| {
        let path = std::env::var_os("METALAMP_AV_LOG")?;
        File::create(path).ok().map(|f| Mutex::new(BufWriter::new(f)))
    })
    .as_ref()
}

/// The log is kept.
pub fn on() -> bool {
    log().is_some()
}

/// A line of the log, written through at once.
pub fn line(args: std::fmt::Arguments) {
    if let Some(log) = log() {
        let mut w = log.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(w, "{args}");
        let _ = w.flush();
    }
}
