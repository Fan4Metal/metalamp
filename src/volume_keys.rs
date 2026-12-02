//! The volume keys of keyboards and headsets (`VK_VOLUME_UP`, `_DOWN`,
//! `_MUTE`) as the player's volume and mute, while `settings.volume_keys`
//! asks for it. Windows changes the system's volume on them before the
//! active window could answer (winit skips `DefWindowProc` for keys, and
//! the volume changes anyway), so the window's messages cannot take them: a
//! low-level keyboard hook (`WH_KEYBOARD_LL`) sees them first and keeps
//! them from Windows. The hook lives on a thread of its own with its own
//! message loop, and does nothing that can wait: Windows passes a key on
//! when the hook answers late (`LowLevelHooksTimeout`) and may drop the
//! hook, and waking the window (`win::hook_volume`, egui's
//! `request_repaint`) waits for egui's lock while a frame holds it. What the
//! hook saw goes down a channel to a second thread, which queues the key as
//! `win::Hooked::Volume` and logs it. Made only while the setting is on, and
//! the hook looks at these three keys only.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};

use crate::win::VolumeKey;

/// The keys are taken only while a window of this process is active
/// ([`set_only_own`]).
static ONLY_OWN: AtomicBool = AtomicBool::new(true);

/// The way from the hook to the forwarding thread, while there is a hook.
static FORWARD: Mutex<Option<Sender<Seen>>> = Mutex::new(None);

/// A volume key the hook saw.
#[derive(Clone, Copy, Debug)]
struct Seen {
    key: VolumeKey,
    /// Pressed (else released).
    down: bool,
    /// Taken (kept from Windows), else passed on.
    taken: bool,
    /// Sent by a program (`SendInput`), not by a device.
    injected: bool,
    /// The process of the active window (0: none).
    foreground: u32,
}

/// The hook's thread and the forwarding one; dropped, the hook is taken
/// away.
pub struct Hook {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
    forward: Option<std::thread::JoinHandle<()>>,
}

impl Hook {
    /// The hook set on a thread of its own; `None` if Windows refused it.
    pub fn new() -> Option<Hook> {
        let (seen_tx, seen_rx) = std::sync::mpsc::channel::<Seen>();
        let forward = std::thread::Builder::new()
            .name("volume keys forward".into())
            .spawn(move || {
                let own = std::process::id();
                let mut names: std::collections::HashMap<u32, String> = Default::default();
                for seen in seen_rx {
                    if seen.down && log::log_enabled!(log::Level::Debug) {
                        let name = names
                            .entry(seen.foreground)
                            .or_insert_with(|| process_name(seen.foreground));
                        log::debug!(
                            "volume key {:?} {} (active window's process {} {}{}{})",
                            seen.key,
                            if seen.taken { "taken" } else { "passed on" },
                            seen.foreground,
                            name,
                            if seen.foreground == own { ", this one" } else { "" },
                            if seen.injected { ", injected" } else { "" },
                        );
                    }
                    if seen.taken && seen.down {
                        crate::win::hook_volume(seen.key);
                    }
                }
            })
            .ok()?;
        if let Ok(mut f) = FORWARD.lock() {
            *f = Some(seen_tx);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::Builder::new()
            .name("volume keys".into())
            .spawn(move || run(tx))
            .ok();
        let thread = match join.as_ref().map(|_| rx.recv()) {
            Some(Ok(Some(thread))) => thread,
            _ => {
                if let Some(join) = join {
                    let _ = join.join();
                }
                stop_forwarding(forward);
                return None;
            }
        };
        log::debug!("volume keys hooked (process {})", std::process::id());
        Some(Hook {
            thread,
            join,
            forward: Some(forward),
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        if let Some(forward) = self.forward.take() {
            stop_forwarding(forward);
        }
        log::debug!("volume keys let go");
    }
}

/// The channel closed (its sender dropped) and the forwarding thread,
/// whose loop then ends, waited for.
fn stop_forwarding(forward: std::thread::JoinHandle<()>) {
    if let Ok(mut f) = FORWARD.lock() {
        *f = None;
    }
    let _ = forward.join();
}

/// Whether the keys are taken only while a window of this process is
/// active; else they are taken whatever window is.
pub fn set_only_own(on: bool) {
    ONLY_OWN.store(on, Ordering::Relaxed);
}

/// The hook's thread: the hook set, its thread id sent (`None`: refused),
/// messages pumped until `WM_QUIT`, the hook taken away.
fn run(tx: std::sync::mpsc::Sender<Option<u32>>) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
        WH_KEYBOARD_LL,
    };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // The thread's message queue made, so that WM_QUIT can be posted to it.
    unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0) };
    if hook.is_null() {
        log::warn!(
            "volume keys: SetWindowsHookExW failed: {}",
            std::io::Error::last_os_error()
        );
        let _ = tx.send(None);
        return;
    }
    let _ = tx.send(Some(unsafe { GetCurrentThreadId() }));
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {}
    unsafe { UnhookWindowsHookEx(hook) };
}

/// The volume key of a virtual key code.
fn volume_vk(vk: u32) -> Option<VolumeKey> {
    match vk {
        0xAD => Some(VolumeKey::Mute), // VK_VOLUME_MUTE
        0xAE => Some(VolumeKey::Down), // VK_VOLUME_DOWN
        0xAF => Some(VolumeKey::Up),   // VK_VOLUME_UP
        _ => None,
    }
}

/// The file name of process `pid`'s exe, for the log (`?` when it cannot be
/// read).
fn process_name(pid: u32) -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    if pid == 0 {
        return "-".into();
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return "?".into();
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return "?".into();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

/// The process of the active window (0: none).
fn foreground_process() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return 0;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

/// The hook: a volume key, when it is the player's, is sent to the
/// forwarding thread (pressed; held, it repeats as Windows' own volume
/// does) and kept from Windows (pressed and released alike). Quick, and
/// never waits for a lock: it holds up every key typed.
unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_KEYDOWN, WM_SYSKEYDOWN,
    };
    if code == HC_ACTION as i32 && lparam != 0 {
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if let Some(key) = volume_vk(info.vkCode) {
            let foreground = foreground_process();
            let taken = !ONLY_OWN.load(Ordering::Relaxed) || foreground == std::process::id();
            let seen = Seen {
                key,
                down: matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN),
                taken,
                injected: info.flags & LLKHF_INJECTED != 0,
                foreground,
            };
            // Busy only while the hook is made or dropped.
            if let Ok(f) = FORWARD.try_lock()
                && let Some(tx) = f.as_ref()
            {
                let _ = tx.send(seen);
            }
            if taken {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::volume_vk;
    use crate::win::VolumeKey;

    #[test]
    fn volume_keys() {
        assert_eq!(volume_vk(0xAF), Some(VolumeKey::Up));
        assert_eq!(volume_vk(0xAE), Some(VolumeKey::Down));
        assert_eq!(volume_vk(0xAD), Some(VolumeKey::Mute));
        assert_eq!(volume_vk(0xB3), None);
    }

    /// The hook is set and taken away (no key is pressed).
    #[test]
    #[ignore]
    fn hook_is_set_and_dropped() {
        let hook = super::Hook::new().expect("hook");
        drop(hook);
        assert!(super::FORWARD.lock().unwrap().is_none());
    }
}
