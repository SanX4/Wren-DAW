//! What Wren and a helper process share for each block of audio: a piece of
//! memory laid out as [`Block`], and two events that say "go" and "done".

use ld_engine::MAX_BLOCK;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU32, AtomicU64};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, PAGE_READWRITE,
    UnmapViewOfFile,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForMultipleObjects,
};

/// The right to wait on an object.
const SYNCHRONIZE: u32 = 0x0010_0000;

/// Setting changes carried in one block. More wait for the next.
pub const MAX_CHANGES: usize = 256;
/// In a setting change, for one that is not at a place in the block: a change
/// of the plugin's settings rather than automation.
pub const NOT_IN_BLOCK: u32 = u32::MAX;
/// Notes and controller moves carried in one block. More are dropped.
pub const MAX_MIDI: usize = 512;

/// The block uses the key (sidechain) input.
pub const KEYED: u32 = 1;
/// Release every sounding note before the block.
pub const NOTES_OFF: u32 = 2;
/// Clear the plugin's delay lines and tails before the block.
pub const RESET: u32 = 4;
/// The transport fields are new.
pub const TRANSPORT: u32 = 8;
/// Switch the sidechain input on, or off, before the block (`SIDECHAIN_ON` says which).
pub const SIDECHAIN: u32 = 16;
pub const SIDECHAIN_ON: u32 = 32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MidiEvent {
    pub offset: u32,
    /// A MIDI message on channel 1: a note, the pedal, the pitch wheel or a
    /// controller.
    pub message: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TransportBlock {
    pub playing: u32,
    pub recording: u32,
    pub numerator: u32,
    pub denominator: u32,
    pub tempo: f64,
    pub samples: i64,
    pub seconds: f64,
    pub quarters: f64,
    pub bar_start: f64,
    pub bar: i64,
}

impl TransportBlock {
    pub fn from(t: &soundcraft_dsp::Transport) -> Self {
        TransportBlock {
            playing: u32::from(t.playing),
            recording: u32::from(t.recording),
            numerator: t.numerator,
            denominator: t.denominator,
            tempo: t.tempo,
            samples: t.samples,
            seconds: t.seconds,
            quarters: t.quarters,
            bar_start: t.bar_start,
            bar: t.bar,
        }
    }

    pub fn to_transport(self) -> soundcraft_dsp::Transport {
        soundcraft_dsp::Transport {
            playing: self.playing != 0,
            recording: self.recording != 0,
            tempo: self.tempo,
            numerator: self.numerator,
            denominator: self.denominator,
            samples: self.samples,
            seconds: self.seconds,
            quarters: self.quarters,
            bar_start: self.bar_start,
            bar: self.bar,
        }
    }
}

/// The shared memory. Wren fills in a block and raises `sequence`; the helper
/// processes it and sets `done` to the same number. Each side touches the
/// plain fields only while the other is not: Wren between `done` and the next
/// `sequence`, the helper between `sequence` and `done`.
#[repr(C)]
pub struct Block {
    pub sequence: AtomicU64,
    pub done: AtomicU64,
    /// Set by the helper while running.
    pub latency: AtomicU32,
    pub tail: AtomicU64,
    /// Set by the helper once the plugin has asked to be restarted.
    pub restart: AtomicU32,
    pub frames: u32,
    pub flags: u32,
    pub change_count: u32,
    pub midi_count: u32,
    pub transport: TransportBlock,
    /// Each change's setting by its place in the plugin's list, its value and
    /// its place in the block, or [`NOT_IN_BLOCK`].
    pub changes: [(u32, f32, u32); MAX_CHANGES],
    pub midi: [MidiEvent; MAX_MIDI],
    /// Left and right in and out, then the key's left and right.
    pub audio: [[f32; MAX_BLOCK]; 4],
}

fn wide(name: &str) -> Vec<u16> {
    OsStr::new(name).encode_wide().chain(Some(0)).collect()
}

/// A Windows handle closed when dropped.
pub struct Handle(pub HANDLE);

// SAFETY: kernel handles may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The shared memory, mapped into this process.
pub struct Mapping {
    _handle: Handle,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// SAFETY: the view is plain memory; the protocol on `Block` keeps the two
// sides apart.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    pub fn create(name: &str) -> Result<Self, String> {
        let size = std::mem::size_of::<Block>();
        // SAFETY: a new mapping backed by the paging file, named so the helper
        // can open it. It starts zeroed.
        let handle = unsafe {
            CreateFileMappingW(
                -1isize as HANDLE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                size as u32,
                wide(name).as_ptr(),
            )
        };
        Self::map(handle)
    }

    pub fn open(name: &str) -> Result<Self, String> {
        // SAFETY: opens a mapping made by the parent.
        let handle = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, wide(name).as_ptr()) };
        Self::map(handle)
    }

    fn map(handle: HANDLE) -> Result<Self, String> {
        if handle.is_null() {
            return Err(format!("could not share memory: {}", std::io::Error::last_os_error()));
        }
        let handle = Handle(handle);
        // SAFETY: maps the whole mapping, which is the size of a `Block`.
        let view = unsafe { MapViewOfFile(handle.0, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<Block>()) };
        if view.Value.is_null() {
            return Err(format!("could not map shared memory: {}", std::io::Error::last_os_error()));
        }
        Ok(Mapping { _handle: handle, view })
    }

    pub fn block(&self) -> *mut Block {
        self.view.Value.cast()
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the view was mapped by us and is unmapped once.
        unsafe { UnmapViewOfFile(self.view) };
    }
}

/// An auto-reset event.
pub struct Event(Handle);

impl Event {
    pub fn create(name: &str) -> Result<Self, String> {
        // SAFETY: a new auto-reset event, not set.
        let handle = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(name).as_ptr()) };
        Self::check(handle)
    }

    pub fn open(name: &str) -> Result<Self, String> {
        // SAFETY: opens an event made by the parent.
        let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, 0, wide(name).as_ptr()) };
        Self::check(handle)
    }

    fn check(handle: HANDLE) -> Result<Self, String> {
        if handle.is_null() {
            Err(format!("could not make an event: {}", std::io::Error::last_os_error()))
        } else {
            Ok(Event(Handle(handle)))
        }
    }

    pub fn set(&self) {
        // SAFETY: a valid event handle.
        unsafe { SetEvent(self.0.0) };
    }

    pub fn raw(&self) -> HANDLE {
        self.0.0
    }
}

/// What waiting on an event and a process gave.
#[derive(Debug, PartialEq)]
pub enum Woken {
    Event,
    /// The process ended.
    Ended,
    TimedOut,
}

/// Waits for `event` to be set or `process` to end, for up to `ms`
/// milliseconds (`u32::MAX` waits for ever). Allocates nothing.
pub fn wait(event: HANDLE, process: HANDLE, ms: u32) -> Woken {
    let handles = [event, process];
    // SAFETY: two valid handles that stay open while waiting.
    let result = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, ms) };
    match result {
        r if r == WAIT_OBJECT_0 => Woken::Event,
        r if r == WAIT_OBJECT_0 + 1 => Woken::Ended,
        WAIT_TIMEOUT => Woken::TimedOut,
        // A handle that is no longer valid: treat it as gone.
        _ => Woken::Ended,
    }
}
