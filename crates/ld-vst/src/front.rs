//! Keeping the windows of plugins in helper processes in front of Wren's.
//!
//! A plugin window inside Wren is owned by Wren's window, which keeps it on
//! top. A helper's window cannot safely be: owning across processes ties their
//! input together, so a frozen plugin would freeze Wren. Instead Wren puts the
//! helpers' windows above its own again whenever it is brought forward.

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, HWND_TOP, IsWindowVisible, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};

/// The visible top-level windows of these processes, the front one first.
fn windows_of(processes: &[u32]) -> Vec<HWND> {
    struct Found<'a> {
        processes: &'a [u32],
        windows: Vec<HWND>,
    }
    unsafe extern "system" fn add(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the struct passed below, alive for the whole call.
        let found = unsafe { &mut *(found as *mut Found) };
        let mut process = 0;
        // SAFETY: plain queries about a window that is being listed.
        unsafe {
            GetWindowThreadProcessId(window, &mut process);
            if found.processes.contains(&process) && IsWindowVisible(window) != 0 {
                found.windows.push(window);
            }
        }
        1
    }
    let mut found = Found { processes, windows: Vec::new() };
    // SAFETY: the callback only uses `found`, which outlives the call.
    unsafe { EnumWindows(Some(add), &mut found as *mut Found as LPARAM) };
    found.windows
}

/// Puts `windows`, listed front first, in front of the others without giving
/// any of them the keyboard. Nothing waits for their programs.
fn raise(windows: &[HWND]) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // The back one first, so that they keep their order.
    for &window in windows.iter().rev() {
        // SAFETY: a window that has gone just makes this fail.
        unsafe { SetWindowPos(window, HWND_TOP, 0, 0, 0, 0, flags) };
    }
}

/// Brings the windows of these helper processes to the front.
pub(crate) fn raise_windows_of(processes: &[u32]) {
    if !processes.is_empty() {
        raise(&windows_of(processes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GW_HWNDNEXT, GetWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        WS_VISIBLE,
    };

    /// A window far off the screen, so that nothing is seen of the test.
    fn window() -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a plain window of a system class.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                -30_000,
                -30_000,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!window.is_null());
        window
    }

    fn is_above(front: HWND, back: HWND) -> bool {
        let mut at = front;
        while !at.is_null() {
            // SAFETY: walks the desktop's windows from one of ours.
            at = unsafe { GetWindow(at, GW_HWNDNEXT) };
            if at == back {
                return true;
            }
        }
        false
    }

    #[test]
    fn raised_windows_come_to_the_front_in_their_own_order() {
        let (first, second, third) = (window(), window(), window());
        assert!(is_above(third, first), "the newest is in front");
        // SAFETY: takes nothing and gives this program's id.
        let own = unsafe { GetCurrentProcessId() };
        let listed = windows_of(&[own]);
        assert!([first, second, third].iter().all(|w| listed.contains(w)));

        raise(&[second, first]);
        assert!(is_above(second, first) && is_above(first, third), "raised above the third, as they were");
        assert!(windows_of(&[]).is_empty());
        for window in [first, second, third] {
            // SAFETY: windows made above, on this thread.
            unsafe { DestroyWindow(window) };
        }
    }
}
