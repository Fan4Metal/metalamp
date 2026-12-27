//! The volume keys of keyboards and headsets (`VK_VOLUME_UP`, `_DOWN`,
//! `_MUTE`) as the player's volume and mute, while `settings.volume_keys`
//! asks for it: registered as hot keys (`RegisterHotKey`, as Volume Control
//! does), which Windows hands to their owner instead of setting the
//! system's volume.
//!
//! A low-level keyboard hook (`WH_KEYBOARD_LL`) came first and was not
//! enough: on a PC whose volume keys come in marked `LLKHF_INJECTED`, a key
//! pressed while the player's window was in front never reached the hook;
//! it came to the window as a plain `WM_KEYDOWN`, and the system's volume
//! changed too. The window's subclass still takes such a key
//! (`win::volume_vk`) and the volume `WM_APPCOMMAND`, as a second way.
//!
//! The hot keys live on a thread of their own (`WM_HOTKEY` comes to the
//! thread, no window needed). `window` registers them only while a window
//! of this process is active: the thread follows the active window with
//! `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`. A hot key another program
//! holds (Volume Control) cannot be registered: logged, left to it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK;

use crate::win::VolumeKey;

/// The keys are the player's only while a window of this process is active
/// ([`set_only_own`]).
static ONLY_OWN: AtomicBool = AtomicBool::new(true);
/// The hot keys' thread (0: none), told when `ONLY_OWN` changes.
static THREAD: AtomicU32 = AtomicU32::new(0);

/// Posted to the thread: register or let go of the keys as `ONLY_OWN` and
/// the active window now want.
const WM_FOLLOW: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;

/// The hot keys, their ids being their places here plus one.
const KEYS: [(VolumeKey, u32); 3] = [
    (VolumeKey::Up, 0xAF),   // VK_VOLUME_UP
    (VolumeKey::Down, 0xAE), // VK_VOLUME_DOWN
    (VolumeKey::Mute, 0xAD), // VK_VOLUME_MUTE
];

/// The hot keys' thread; dropped, the keys are let go.
pub struct Hook {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Hook {
    /// The thread started; `None` if it could not be.
    pub fn new() -> Option<Hook> {
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::Builder::new()
            .name("volume keys".into())
            .spawn(move || run(tx))
            .ok()?;
        let Ok(thread) = rx.recv() else {
            let _ = join.join();
            return None;
        };
        THREAD.store(thread, Ordering::Relaxed);
        log::debug!("volume keys: thread started (process {})", std::process::id());
        Some(Hook {
            thread,
            join: Some(join),
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        THREAD.store(0, Ordering::Relaxed);
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        log::debug!("volume keys let go");
    }
}

/// Whether the keys are the player's only while a window of this process
/// is active; else whatever window is.
pub fn set_only_own(on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
    if ONLY_OWN.swap(on, Ordering::Relaxed) != on {
        let thread = THREAD.load(Ordering::Relaxed);
        if thread != 0 {
            unsafe { PostThreadMessageW(thread, WM_FOLLOW, 0, 0) };
        }
    }
}

/// The hot keys registered now (by their place in [`KEYS`]); the thread's
/// own.
struct Registered([bool; 3]);

impl Registered {
    /// Registered or let go as wanted now.
    fn follow(&mut self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
        let wanted = !ONLY_OWN.load(Ordering::Relaxed) || own_foreground();
        for (i, (key, vk)) in KEYS.iter().enumerate() {
            let id = i as i32 + 1;
            if wanted && !self.0[i] {
                // Held, the key repeats, as Windows' own volume does.
                if unsafe { RegisterHotKey(std::ptr::null_mut(), id, 0, *vk) } != 0 {
                    self.0[i] = true;
                } else {
                    log::warn!(
                        "volume keys: {key:?} cannot be registered (another program holds it?): {}",
                        std::io::Error::last_os_error()
                    );
                }
            } else if !wanted && self.0[i] {
                unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
                self.0[i] = false;
            }
        }
        log::debug!("volume keys registered: {:?}", self.0);
    }

    fn let_go(&mut self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
        for (i, on) in self.0.iter_mut().enumerate() {
            if *on {
                unsafe { UnregisterHotKey(std::ptr::null_mut(), i as i32 + 1) };
                *on = false;
            }
        }
    }
}

thread_local! {
    /// The thread's hot keys, for the active window's event.
    static REGISTERED: std::cell::RefCell<Registered> =
        const { std::cell::RefCell::new(Registered([false; 3])) };
}

/// The thread: its id sent, the keys registered as wanted, followed as the
/// active window changes, `WM_HOTKEY` queued as the window's, until
/// `WM_QUIT`.
fn run(tx: std::sync::mpsc::Sender<u32>) {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW,
        WINEVENT_OUTOFCONTEXT, WM_HOTKEY,
    };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // The thread's message queue made, so that messages can be posted to it.
    unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    let _ = tx.send(unsafe { GetCurrentThreadId() });
    let events = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if events.is_null() {
        log::warn!(
            "volume keys: SetWinEventHook failed: {}",
            std::io::Error::last_os_error()
        );
    }
    REGISTERED.with_borrow_mut(Registered::follow);
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        match msg.message {
            WM_HOTKEY => {
                let id = msg.wParam;
                if let Some((key, _)) = id.checked_sub(1).and_then(|i| KEYS.get(i)) {
                    log::debug!("volume key {key:?} by hot key");
                    crate::win::hook_volume(*key);
                }
            }
            WM_FOLLOW => REGISTERED.with_borrow_mut(Registered::follow),
            _ => {}
        }
    }
    REGISTERED.with_borrow_mut(Registered::let_go);
    if !events.is_null() {
        unsafe { UnhookWinEvent(events) };
    }
}

/// Another window became active: the keys follow, when they are the
/// player's only in its own windows.
unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if ONLY_OWN.load(Ordering::Relaxed) {
        REGISTERED.with_borrow_mut(Registered::follow);
    }
}

/// Whether the active window is one of this process's.
fn own_foreground() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid == std::process::id()
}

#[cfg(test)]
mod tests {
    use crate::win::{VolumeKey, volume_vk};

    #[test]
    fn volume_keys() {
        assert_eq!(volume_vk(0xAF), Some(VolumeKey::Up));
        assert_eq!(volume_vk(0xAE), Some(VolumeKey::Down));
        assert_eq!(volume_vk(0xAD), Some(VolumeKey::Mute));
        assert_eq!(volume_vk(0xB3), None);
        for (key, vk) in super::KEYS {
            assert_eq!(volume_vk(vk), Some(key));
        }
    }

    /// The thread starts and stops (the hot keys registered, unless another
    /// program holds them, and let go; no key is pressed).
    #[test]
    #[ignore]
    fn hook_is_set_and_dropped() {
        super::set_only_own(false);
        let hook = super::Hook::new().expect("thread");
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(hook);
        assert_eq!(super::THREAD.load(std::sync::atomic::Ordering::Relaxed), 0);
    }
}
