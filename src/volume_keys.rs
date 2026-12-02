//! The volume keys of keyboards and headsets (`VK_VOLUME_UP`, `_DOWN`,
//! `_MUTE`) as the player's volume and mute, while `settings.volume_keys`
//! asks for it. Windows changes the system's volume on them before the
//! active window could answer (winit skips `DefWindowProc` for keys, and
//! the volume changes anyway), so the window's messages cannot take them: a
//! low-level keyboard hook (`WH_KEYBOARD_LL`) sees them first, queues them
//! as `win::Hooked::Volume` and keeps them from Windows. The hook lives on
//! a thread of its own with its own message loop: Windows drops a hook that
//! answers late (`LowLevelHooksTimeout`), and a frame of the window's may
//! take that long. Made only while the setting is on, and the hook looks at
//! these three keys only.

use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};

/// The keys are taken only while a window of this process is active
/// ([`set_only_own`]).
static ONLY_OWN: AtomicBool = AtomicBool::new(true);

/// The hook's thread; dropped, the hook is taken away.
pub struct Hook {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Hook {
    /// The hook set on a thread of its own; `None` if Windows refused it.
    pub fn new() -> Option<Hook> {
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::Builder::new()
            .name("volume keys".into())
            .spawn(move || run(tx))
            .ok()?;
        match rx.recv() {
            Ok(Some(thread)) => {
                log::debug!("volume keys hooked");
                Some(Hook {
                    thread,
                    join: Some(join),
                })
            }
            _ => {
                let _ = join.join();
                None
            }
        }
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        log::debug!("volume keys let go");
    }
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
fn volume_vk(vk: u32) -> Option<crate::win::VolumeKey> {
    use crate::win::VolumeKey;
    match vk {
        0xAD => Some(VolumeKey::Mute), // VK_VOLUME_MUTE
        0xAE => Some(VolumeKey::Down), // VK_VOLUME_DOWN
        0xAF => Some(VolumeKey::Up),   // VK_VOLUME_UP
        _ => None,
    }
}

/// Whether the active window is one of this process's.
fn own_foreground() -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid == unsafe { GetCurrentProcessId() }
}

/// The hook: a volume key, when it is the player's, is queued (pressed;
/// held, it repeats as Windows' own volume does) and kept from Windows
/// (pressed and released alike). Quick: it holds up every key typed.
unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_SYSKEYDOWN,
    };
    if code == HC_ACTION as i32 && lparam != 0 {
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if let Some(key) = volume_vk(info.vkCode)
            && (!ONLY_OWN.load(Ordering::Relaxed) || own_foreground())
        {
            if matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                crate::win::hook_volume(key);
            }
            return 1;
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
    }
}
