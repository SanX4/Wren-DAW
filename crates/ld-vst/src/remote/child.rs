//! The helper process: loads one plugin, runs its audio on a thread of its
//! own when Wren says "go", and answers requests on its main thread.
//!
//! Requests are read on another thread and passed to the main thread through
//! a hidden window, so that they are still answered while a plugin shows a
//! dialog of its own. A timer on the same window looks after the plugin's
//! window.

use super::shared::{Event, Handle, KEYED, Mapping, NOTES_OFF, RESET, TRANSPORT, Woken};
use super::wire::{self, Reader, Writer};
use super::HOST_FLAG;
use ld_engine::MAX_BLOCK;
use soundcraft_dsp::{Plugin, PluginEditor, PluginInfo, PluginStateReader};
use std::cell::RefCell;
use std::ffi::OsString;
use std::fs::File;
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, OpenProcess, PROCESS_SYNCHRONIZE, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumThreadWindows, GetMessageW, GetWindowRect, HWND_MESSAGE,
    IsWindowVisible, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SetTimer, SetWindowPos, TranslateMessage, WM_APP, WM_TIMER, WNDCLASSW,
};

/// How often the plugin's window is looked after, in milliseconds.
const WINDOW_TICK_MS: u32 = 15;
const REQUEST: u32 = WM_APP + 1;
/// Settings are read this long after a change announced without saying what,
/// and no more often than the second figure, for Wren to give back after a
/// crash.
const SNAPSHOT_AFTER: Duration = Duration::from_millis(100);
const SNAPSHOT_EVERY: Duration = Duration::from_millis(500);

/// Runs as a plugin's helper if the arguments ask for that, and gives the exit
/// code. `None` when they do not.
pub fn run_child_if_asked(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    if args.next()? != HOST_FLAG {
        return None;
    }
    let pipe: usize = args.next()?.to_str()?.parse().ok()?;
    // SAFETY: the parent passed the inheritable write end of its pipe.
    let replies = unsafe { File::from_raw_handle(pipe as _) };
    Some(match run(replies) {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

struct Setup {
    kind: String,
    file: PathBuf,
    sample_rate: u32,
    offline: bool,
    keyed: bool,
    state: Option<Vec<u8>>,
    memory: String,
    go: String,
    done: String,
    parent: u32,
}

fn read_setup(frame: &[u8]) -> Option<Setup> {
    let (tag, mut r) = Reader::new(frame)?;
    if tag != wire::SETUP {
        return None;
    }
    Some(Setup {
        kind: r.str()?,
        file: PathBuf::from(r.str()?),
        sample_rate: r.u32()?,
        offline: r.bool()?,
        keyed: r.bool()?,
        state: r.opt_bytes()?.map(<[u8]>::to_vec),
        memory: r.str()?,
        go: r.str()?,
        done: r.str()?,
        parent: r.u32()?,
    })
}

/// What the main thread works with.
struct Main {
    replies: File,
    requests: Receiver<Vec<u8>>,
    editor: Option<Box<dyn PluginEditor>>,
    reader: Option<Box<dyn PluginStateReader>>,
    window_open: bool,
    /// When to read the settings for Wren, and when they were last read so.
    snapshot_due: Option<Instant>,
    snapshot_read: Option<Instant>,
}

thread_local! {
    static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) };
}

fn run(mut replies: File) -> Result<(), String> {
    // The lock is let go of at once: the thread that reads requests needs it.
    let frame = wire::receive(&mut std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let setup = read_setup(&frame).ok_or("damaged setup")?;
    let fail = |replies: &mut File, reason: String| {
        let _ = wire::send(replies, &Writer::new(wire::FAILED).str(&reason));
        Err(reason)
    };

    let mapping = match Mapping::open(&setup.memory) {
        Ok(m) => m,
        Err(e) => return fail(&mut replies, e),
    };
    let (go, done) = match (Event::open(&setup.go), Event::open(&setup.done)) {
        (Ok(go), Ok(done)) => (go, done),
        (Err(e), _) | (_, Err(e)) => return fail(&mut replies, e),
    };
    // SAFETY: asks only to wait for the parent.
    let parent = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, setup.parent) };
    if parent.is_null() {
        return fail(&mut replies, "Wren is gone".into());
    }
    let parent = Handle(parent);

    let (mut plugin, sidechain_input) =
        match crate::host::instantiate(&setup.file, &setup.kind, setup.sample_rate, setup.offline, setup.keyed) {
            Ok(loaded) => loaded,
            Err(reason) => return fail(&mut replies, reason),
        };
    let warning = setup.state.as_ref().is_some_and(|s| !plugin.load_state(s));
    // As when loaded inside Wren: a new plugin is given its own first settings.
    if setup.state.is_none() && !setup.offline {
        if let Some(own) = plugin.save_state() {
            plugin.load_state(&own);
        }
    }
    let editor = plugin.editor();
    let reader = plugin.state_reader();
    let info = plugin.info();
    // SAFETY: atomics in the mapping.
    unsafe {
        (*mapping.block()).latency.store(plugin.latency() as u32, Relaxed);
        (*mapping.block()).tail.store(plugin.tail_samples() as u64, Relaxed);
    }
    let ready = wire::write_info(Writer::new(wire::READY), info)
        .bool(warning)
        .bool(sidechain_input)
        .bool(editor.is_some())
        .bool(reader.is_some());
    wire::send(&mut replies, &ready).map_err(|e| e.to_string())?;

    let stop = Arc::new(AtomicBool::new(false));
    let audio = {
        let stop = stop.clone();
        let parent = parent.0 as usize;
        std::thread::spawn(move || audio_thread(plugin, info, mapping, go, done, parent as HANDLE, &stop))
    };

    let window = message_window()?;
    let (sender, requests) = channel();
    let hwnd = window as usize;
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let frame = wire::receive(&mut input).unwrap_or_else(|_| Writer::new(wire::QUIT).0);
            let quit = frame.first() == Some(&wire::QUIT);
            if sender.send(frame).is_err() {
                break;
            }
            // SAFETY: posting to our own window, which lives until the program ends.
            unsafe { PostMessageW(hwnd as HWND, REQUEST, 0, 0) };
            if quit {
                break;
            }
        }
    });
    let main = Main { replies, requests, editor, reader, window_open: false, snapshot_due: None, snapshot_read: None };
    MAIN.with(|m| *m.borrow_mut() = Some(main));

    // SAFETY: a plain message loop on the thread that owns the windows.
    unsafe {
        SetTimer(window, 1, WINDOW_TICK_MS, None);
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    MAIN.with(|m| {
        if let Some(main) = m.borrow_mut().as_mut() {
            if let Some(editor) = &mut main.editor {
                editor.close();
            }
        }
        *m.borrow_mut() = None;
    });
    stop.store(true, Release);
    // Wakes the audio thread so that it sees the stop.
    if let Ok(go) = Event::open(&setup.go) {
        go.set();
    }
    // Destroyed on the thread that made it. If that hangs, Wren ends this process.
    if let Ok(plugin) = audio.join() {
        drop(plugin);
    }
    soundcraft_vst3_host::shutdown();
    Ok(())
}

fn message_window() -> Result<HWND, String> {
    let class: Vec<u16> = "WrenPluginHelper\0".encode_utf16().collect();
    // SAFETY: registers a class with a static window procedure and makes a
    // message-only window of it.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err(format!("could not make a window: {}", std::io::Error::last_os_error()));
        }
        Ok(hwnd)
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        REQUEST => {
            handle_requests();
            0
        }
        WM_TIMER => {
            look_after_window();
            read_settings_if_due();
            0
        }
        // SAFETY: the default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Answers every request waiting. Called again from inside a plugin's dialog,
/// it finds the queue as the outer call left it.
fn handle_requests() {
    loop {
        // Taken out of the cell one at a time, so that a plugin that runs the
        // message loop while answering does not find it borrowed.
        // Inside a call into the plugin, the outer loop answers the rest.
        let next = MAIN.with(|m| m.try_borrow().ok().and_then(|main| main.as_ref()?.requests.try_recv().ok()));
        let Some(frame) = next else { return };
        let Some((tag, mut r)) = Reader::new(&frame) else { continue };
        if tag == wire::QUIT {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            return;
        }
        let answer = with_main(|main| answer(main, tag, &mut r)).flatten();
        if let Some(answer) = answer {
            with_main(|main| {
                let _ = wire::send(&mut main.replies, &answer);
            });
        }
    }
}

fn with_main<T>(f: impl FnOnce(&mut Main) -> T) -> Option<T> {
    // The editor is taken out while a call into the plugin runs, which may
    // dispatch messages that come back here.
    MAIN.with(|m| m.try_borrow_mut().ok().and_then(|mut main| main.as_mut().map(f)))
}

fn answer(main: &mut Main, tag: u8, r: &mut Reader) -> Option<Writer> {
    match tag {
        wire::SAVE_STATE => {
            let id = r.u32()?;
            let state = main.reader.as_mut().and_then(|reader| reader.save_state());
            Some(Writer::new(wire::STATE).u32(id).opt_bytes(state.as_deref()))
        }
        wire::RESTORE_STATE => {
            let (id, data) = (r.u32()?, r.bytes()?);
            let taken = main.reader.as_mut().is_some_and(|reader| reader.restore_state(data));
            Some(Writer::new(wire::DONE).u32(id).bool(taken))
        }
        wire::OPEN_WINDOW => {
            let id = r.u32()?;
            let over = match r.bool() {
                Some(true) => Some([r.u32()? as i32, r.u32()? as i32, r.u32()? as i32, r.u32()? as i32]),
                _ => None,
            };
            let shown_before = shown_windows();
            let result = match &mut main.editor {
                Some(editor) => editor.open(),
                None => Err("This plugin has no window of its own.".to_string()),
            };
            // A window that has just appeared goes over Wren's, on its screen.
            // Without this it opens on the main screen, wherever Wren is.
            if let (Ok(()), Some(over)) = (&result, over) {
                for window in shown_windows().into_iter().filter(|w| !shown_before.contains(w)) {
                    place_over(window, over);
                }
            }
            main.window_open |= result.is_ok();
            Some(Writer::new(wire::OPENED).u32(id).opt_str(result.err().as_deref()))
        }
        wire::CLOSE_WINDOW => {
            if let Some(editor) = &mut main.editor {
                editor.close();
            }
            main.window_open = false;
            None
        }
        wire::SET_UI_PARAM => {
            let (id, value) = (r.str()?, r.f32()?);
            if let Some(editor) = &mut main.editor {
                editor.set_param(&id, value);
            }
            None
        }
        wire::VALUE_TEXT => {
            let (n, id, value) = (r.u32()?, r.str()?, r.f32()?);
            let text = main.editor.as_mut().and_then(|e| e.value_text(&id, value));
            Some(Writer::new(wire::TEXT).u32(n).opt_str(text.as_deref()))
        }
        _ => None,
    }
}

/// Passes on what was changed in the plugin's window, and notices it closing.
fn look_after_window() {
    with_main(|main| {
        if !main.window_open {
            return;
        }
        let Some(editor) = &mut main.editor else { return };
        let edits = editor.idle();
        let changed = editor.state_changed();
        let open = editor.is_open();
        if !edits.is_empty() {
            let mut w = Writer::new(wire::EDITS).u32(edits.len() as u32);
            for (id, value) in &edits {
                w = w.str(id).f32(*value);
            }
            let _ = wire::send(&mut main.replies, &w);
        }
        if changed {
            let _ = wire::send(&mut main.replies, &Writer::new(wire::STATE_CHANGED));
            let soonest = main.snapshot_read.map(|read| read + SNAPSHOT_EVERY);
            let due = Instant::now() + SNAPSHOT_AFTER;
            main.snapshot_due.get_or_insert(soonest.map_or(due, |s| s.max(due)));
        }
        if !open {
            main.window_open = false;
            let _ = wire::send(&mut main.replies, &Writer::new(wire::WINDOW_CLOSED));
        }
    });
}

/// Sends Wren the settings once they are due, unless a knob is being turned:
/// reading them can take long enough to be felt in the plugin's window.
fn read_settings_if_due() {
    with_main(|main| {
        if main.snapshot_due.is_none_or(|due| Instant::now() < due) || crate::host::mouse_held() {
            return;
        }
        main.snapshot_due = None;
        main.snapshot_read = Some(Instant::now());
        if let Some(state) = main.reader.as_mut().and_then(|r| r.save_state()) {
            let _ = wire::send(&mut main.replies, &Writer::new(wire::SNAPSHOT).bytes(&state));
        }
    });
}

fn audio_thread(
    mut plugin: Box<dyn Plugin>,
    info: &'static PluginInfo,
    mapping: Mapping,
    go: Event,
    done: Event,
    parent: HANDLE,
    stop: &AtomicBool,
) -> Box<dyn Plugin> {
    // SAFETY: raises this thread's own priority, as audio threads are.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    let mut io = vec![vec![0.0f32; MAX_BLOCK]; 2];
    let mut key = vec![vec![0.0f32; MAX_BLOCK]; 2];
    let mut last = 0;
    let block = mapping.block();
    loop {
        match super::shared::wait(go.raw(), parent, u32::MAX) {
            // Wren is gone, so there is no one to play for.
            Woken::Ended => std::process::exit(0),
            Woken::TimedOut => continue,
            Woken::Event => {}
        }
        if stop.load(Acquire) {
            break;
        }
        // SAFETY: an atomic in the mapping.
        let sequence = unsafe { (*block).sequence.load(Acquire) };
        if sequence == last {
            continue;
        }
        // SAFETY: Wren raised `sequence` after filling the block and does not
        // touch the plain fields until `done` matches it.
        unsafe {
            let b = &mut *block;
            let frames = (b.frames as usize).min(MAX_BLOCK);
            if b.flags & RESET != 0 {
                plugin.reset();
            }
            if b.flags & NOTES_OFF != 0 {
                plugin.all_notes_off();
            }
            if b.flags & TRANSPORT != 0 {
                plugin.set_transport(&b.transport.to_transport());
            }
            for &(index, value) in &b.changes[..(b.change_count as usize).min(b.changes.len())] {
                if let Some(param) = info.params.get(index as usize) {
                    plugin.set_param(param.id, value);
                }
            }
            for event in &b.midi[..(b.midi_count as usize).min(b.midi.len())] {
                let offset = event.offset as usize;
                let [status, first, second] = event.message;
                match status & 0xF0 {
                    0x90 => plugin.note_on(offset, first, second),
                    0x80 => plugin.note_off(offset, first),
                    _ => plugin.midi(offset, event.message),
                }
            }
            for channel in 0..2 {
                io[channel][..frames].copy_from_slice(&b.audio[channel][..frames]);
            }
            if b.flags & KEYED != 0 {
                for channel in 0..2 {
                    key[channel][..frames].copy_from_slice(&b.audio[2 + channel][..frames]);
                }
                plugin.process_with_sidechain(&mut io, &key, frames);
            } else {
                plugin.process(&mut io, frames);
            }
            for channel in 0..2 {
                b.audio[channel][..frames].copy_from_slice(&io[channel][..frames]);
            }
            b.latency.store(plugin.latency() as u32, Relaxed);
            b.tail.store(plugin.tail_samples() as u64, Relaxed);
            b.done.store(sequence, Release);
        }
        last = sequence;
        done.set();
    }
    plugin
}

/// This thread's top-level windows that are on screen.
fn shown_windows() -> Vec<usize> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector passed below, alive for the whole call.
        let list = unsafe { &mut *(list as *mut Vec<usize>) };
        // SAFETY: a window of this thread.
        if unsafe { IsWindowVisible(window) } != 0 {
            list.push(window as usize);
        }
        1
    }
    let mut list: Vec<usize> = Vec::new();
    // SAFETY: the callback only adds to `list`, which outlives the call.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(add), &mut list as *mut Vec<usize> as LPARAM) };
    list
}

/// Moves `window` over the middle of `over` (left, top, right, bottom), kept
/// inside the usable part of the screen `over` is on. Its size stays.
fn place_over(window: usize, [left, top, right, bottom]: [i32; 4]) {
    let window = window as HWND;
    let over = RECT { left, top, right, bottom };
    let mut now = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: plain queries and a move of this thread's own window.
    unsafe {
        if GetWindowRect(window, &mut now) == 0 {
            return;
        }
        let monitor = MonitorFromRect(&over, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let (x, y) = centred((now.right - now.left, now.bottom - now.top), over, info.rcWork);
        SetWindowPos(window, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// The top left corner for a `size` window over the middle of `over`, moved as
/// little as needed to be inside `area`. One too big for it starts at the
/// area's top left, so that its title bar can be dragged.
fn centred((w, h): (i32, i32), over: RECT, area: RECT) -> (i32, i32) {
    let x = over.left + (over.right - over.left - w) / 2;
    let y = over.top + (over.bottom - over.top - h) / 2;
    (x.min(area.right - w).max(area.left), y.min(area.bottom - h).max(area.top))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_windows_open_over_wren_on_its_screen() {
        // Wren maximised on a second screen to the right of a 1920-wide one.
        let second = RECT { left: 1920, top: 0, right: 3840, bottom: 1040 };
        assert_eq!(centred((800, 600), second, second), (2480, 220));
        // Too tall: the title bar stays on screen.
        assert_eq!(centred((1016, 1200), second, second), (2372, 0));
        // Wren half off the screen's right edge.
        let wren = RECT { left: 3400, top: 100, right: 4400, bottom: 900 };
        assert_eq!(centred((800, 600), wren, second), (3040, 200));
    }
}
