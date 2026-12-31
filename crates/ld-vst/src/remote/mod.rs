//! Plugins in helper processes, so that one that crashes or freezes cannot
//! take Wren with it.
//!
//! Each instance runs in its own copy of the program, started with
//! [`HOST_FLAG`] (see [`run_child_if_asked`]). Wren gives it a
//! [`soundcraft_dsp::Plugin`] of its own, [`RemotePlugin`], so that the engine
//! and [`crate::PluginHost`] treat it like any other:
//!
//! * Audio, setting changes, MIDI and the transport cross in shared memory
//!   ([`shared::Block`]), in the same audio block: Wren signals "go" and waits
//!   for "done" or for the helper to end.
//! * Settings and the plugin's window are requests on the helper's standard
//!   input, answered on a pipe of their own. A plugin may write to standard
//!   output itself, so that is not used.
//!
//! If the helper ends, or does not finish a block for [`HUNG_AFTER`], the
//! instance goes silent and says why through [`Watch`].

mod child;
mod shared;
mod wire;

pub use child::run_child_if_asked;

use shared::{
    Block, Event, Handle, KEYED, MAX_CHANGES, MAX_MIDI, Mapping, MidiEvent, NOT_IN_BLOCK, NOTES_OFF, RESET, SIDECHAIN, SIDECHAIN_ON,
    TRANSPORT,
    TransportBlock, Woken,
};
use soundcraft_dsp::{Plugin, PluginEditor, PluginInfo, PluginStateReader};
use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wire::{Reader, Writer};
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::TerminateProcess;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};

/// The program runs as a plugin's helper when this is its first argument.
pub const HOST_FLAG: &str = "--plugin-host";

/// A helper still working on one block after this long is taken to be frozen.
/// Until then its plugin is silent, so this is how long a frozen plugin costs
/// before Wren starts it again. A plugin that is slow for a moment, such as one
/// reading its sounds from disk, must not be cut off: one that stops twice in
/// five minutes stays quiet until **Restart**.
pub const HUNG_AFTER: Duration = Duration::from_secs(2);
/// What starting a helper says when it could not be started at all, as against
/// its plugin failing once it was.
pub const NO_HELPER: &str = "could not start its helper";
/// How long a plugin may take to load.
const LOAD_TIME: Duration = Duration::from_secs(60);
/// How long reading or giving settings may take.
const STATE_TIME: Duration = Duration::from_secs(5);
/// How long opening a window may take.
const WINDOW_TIME: Duration = Duration::from_secs(15);
/// Shortest wait for a block while playing, in milliseconds. Waiting at least
/// this long rides over a moment when the helper was not scheduled.
const LEAST_WAIT_MS: u32 = 20;
/// Wait for the block in which a plugin is switched off and on again, which
/// takes it tens of milliseconds. Giving up sooner would leave this instance a
/// few blocks behind the ones it was restarted with.
const RESTART_WAIT_MS: u32 = 1000;
/// Wait for a block in an export, which has no deadline.
const OFFLINE_WAIT_MS: u32 = 60_000;

const RUNNING: u8 = 0;
const CRASHED: u8 = 1;
const HUNG: u8 = 2;
/// Let go of on purpose: not a problem to report.
const RETIRED: u8 = 3;

/// How a helper is doing, watched from the main thread.
#[derive(Clone)]
pub struct Watch {
    health: Arc<AtomicU8>,
    process: Arc<Process>,
    control: Arc<Control>,
    missed: Arc<AtomicU64>,
}

impl Watch {
    /// Why the plugin has stopped, if it has.
    pub fn stopped(&self) -> Option<&'static str> {
        match self.health.load(Relaxed) {
            RUNNING if self.process.ended() => {
                self.health.store(CRASHED, Relaxed);
                Some("It crashed.")
            }
            RUNNING => None,
            CRASHED => Some("It crashed."),
            HUNG => Some("It stopped responding."),
            _ => None,
        }
    }

    /// Ends a frozen helper, so that it lets go of what it holds.
    pub fn end(&self) {
        self.process.kill();
    }

    pub fn process_id(&self) -> u32 {
        self.process.id
    }

    /// Blocks the plugin never got, its helper being busy with a late one.
    pub fn missed(&self) -> u64 {
        self.missed.load(Relaxed)
    }

    /// The settings the helper has read after a change the plugin announced
    /// without saying what, such as a preset, since this was last asked.
    pub fn take_snapshot(&self) -> Option<Vec<u8>> {
        self.control.drain();
        self.control.inner.lock().ok()?.snapshot.take()
    }
}

/// The helper process.
struct Process {
    child: Mutex<Child>,
    /// For waiting on from the audio thread without a lock.
    handle: HANDLE,
    id: u32,
}

// SAFETY: the raw handle belongs to `child`, which lives as long as this.
unsafe impl Send for Process {}
unsafe impl Sync for Process {}

impl Process {
    fn ended(&self) -> bool {
        self.child.lock().map(|mut c| !matches!(c.try_wait(), Ok(None))).unwrap_or(true)
    }

    fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Requests to the helper's main thread, and what it sends back.
struct Control {
    inner: Mutex<ControlInner>,
    health: Arc<AtomicU8>,
    process: Arc<Process>,
}

struct ControlInner {
    input: Option<ChildStdin>,
    replies: Receiver<Vec<u8>>,
    next: u32,
    edits: Vec<(String, f32)>,
    state_changed: bool,
    window_open: bool,
    snapshot: Option<Vec<u8>>,
}

/// An answer to a request.
enum Answer {
    State(Option<Vec<u8>>),
    Done(bool),
    Opened(Option<String>),
    Text(Option<String>),
}

impl Control {
    fn alive(&self) -> bool {
        self.health.load(Relaxed) == RUNNING
    }

    /// Sends a message that needs no answer.
    fn tell(&self, frame: Writer) {
        if !self.alive() {
            return;
        }
        let Ok(mut inner) = self.inner.lock() else { return };
        if let Some(input) = &mut inner.input {
            if wire::send(input, &frame).is_err() {
                inner.input = None;
            }
        }
    }

    /// Sends a request built by `build` with a fresh number and waits up to
    /// `time` for its answer. Events that arrive meanwhile are kept.
    fn ask(&self, build: impl FnOnce(u32) -> Writer, time: Duration) -> Option<Answer> {
        if !self.alive() {
            return None;
        }
        let mut inner = self.inner.lock().ok()?;
        inner.next = inner.next.wrapping_add(1);
        let id = inner.next;
        let frame = build(id);
        wire::send(inner.input.as_mut()?, &frame).ok()?;
        let deadline = Instant::now() + time;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = match inner.replies.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) if left.is_zero() => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if self.process.ended() {
                        self.health.store(CRASHED, Relaxed);
                        return None;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return None,
            };
            if let Some((got, answer)) = inner.take(&frame) {
                // An answer to a request that already timed out is dropped.
                if got == id {
                    return Some(answer);
                }
            }
        }
    }

    /// Takes in what has arrived without waiting.
    fn drain(&self) {
        let Ok(mut inner) = self.inner.lock() else { return };
        while let Ok(frame) = inner.replies.try_recv() {
            inner.take(&frame);
        }
    }
}

impl ControlInner {
    /// Keeps an event, or gives an answer with its request's number.
    fn take(&mut self, frame: &[u8]) -> Option<(u32, Answer)> {
        let (tag, mut r) = Reader::new(frame)?;
        match tag {
            wire::EDITS => {
                for _ in 0..r.u32()? {
                    let (id, value) = (r.str()?, r.f32()?);
                    self.edits.push((id, value));
                }
                None
            }
            wire::STATE_CHANGED => {
                self.state_changed = true;
                None
            }
            wire::WINDOW_CLOSED => {
                self.window_open = false;
                None
            }
            wire::SNAPSHOT => {
                self.snapshot = Some(r.bytes()?.to_vec());
                None
            }
            wire::STATE => Some((r.u32()?, Answer::State(r.opt_bytes()?.map(<[u8]>::to_vec)))),
            wire::DONE => Some((r.u32()?, Answer::Done(r.bool()?))),
            wire::OPENED => Some((r.u32()?, Answer::Opened(r.opt_str()?))),
            wire::TEXT => Some((r.u32()?, Answer::Text(r.opt_str()?))),
            _ => None,
        }
    }
}

/// A plugin running in a helper process.
pub struct RemotePlugin {
    info: &'static PluginInfo,
    mapping: Mapping,
    go: Event,
    done: Event,
    process: Arc<Process>,
    control: Arc<Control>,
    health: Arc<AtomicU8>,
    has_editor: bool,
    has_reader: bool,
    can_switch_sidechain: bool,
    sample_rate: u32,
    offline: bool,
    /// The last block handed over.
    sent: u64,
    /// When the block still being worked on was handed over, if it is late.
    late_since: Option<Instant>,
    /// See [`Watch::missed`].
    missed: Arc<AtomicU64>,
    changes: [(u32, f32, u32); MAX_CHANGES],
    change_count: usize,
    midi: [MidiEvent; MAX_MIDI],
    midi_count: usize,
    flags: u32,
    transport: TransportBlock,
}

/// A started helper: the plugin, whether its saved settings could not be
/// restored, whether it has a sidechain input, and how to watch it.
pub struct Started {
    pub plugin: RemotePlugin,
    pub warning: bool,
    pub sidechain_input: bool,
    pub watch: Watch,
}

/// What a helper is asked to load.
pub struct Request<'a> {
    pub helper: &'a Path,
    pub kind: &'a str,
    pub file: &'a Path,
    pub sample_rate: u32,
    pub offline: bool,
    pub keyed: bool,
    pub state: Option<&'a [u8]>,
}

/// A pipe whose write end the helper inherits. Gives our read end as a file
/// and the write end's handle.
fn reply_pipe() -> Result<(File, Handle), String> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 1,
    };
    let (mut read, mut write): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: two out-pointers to fill in, and attributes that live through the call.
    if unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) } == 0 {
        return Err(format!("could not make a pipe: {}", std::io::Error::last_os_error()));
    }
    // Only the write end goes to the helper.
    // SAFETY: a handle we just made.
    unsafe { SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0) };
    // SAFETY: the read handle is ours alone from here on.
    Ok((unsafe { File::from_raw_handle(read as _) }, Handle(write)))
}

/// Starts a helper for one instance and waits until its plugin is loaded.
pub fn start(request: &Request) -> Result<Started, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!("Local\\Wren-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed));
    let (map_name, go_name, done_name) = (format!("{name}-memory"), format!("{name}-go"), format!("{name}-done"));
    let mapping = Mapping::create(&map_name)?;
    let (go, done) = (Event::create(&go_name)?, Event::create(&done_name)?);
    let (replies_file, write_end) = reply_pipe()?;

    let mut command = Command::new(request.helper);
    command
        .arg(HOST_FLAG)
        .arg((write_end.0 as usize).to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| format!("{NO_HELPER}: {e}"))?;
    // The helper has its own copy now; without closing ours, its end would
    // never be noticed.
    drop(write_end);
    let input = child.stdin.take();
    let handle = child.as_raw_handle() as HANDLE;
    let id = child.id();
    let process = Arc::new(Process { child: Mutex::new(child), handle, id });

    let (sender, replies) = channel();
    std::thread::spawn(move || {
        let mut file = replies_file;
        while let Ok(frame) = wire::receive(&mut file) {
            if sender.send(frame).is_err() {
                break;
            }
        }
    });

    let health = Arc::new(AtomicU8::new(RUNNING));
    let control = Arc::new(Control {
        inner: Mutex::new(ControlInner {
            input,
            replies,
            next: 0,
            edits: Vec::new(),
            state_changed: false,
            window_open: false,
            snapshot: None,
        }),
        health: health.clone(),
        process: process.clone(),
    });
    let setup = Writer::new(wire::SETUP)
        .str(request.kind)
        .str(&request.file.to_string_lossy())
        .u32(request.sample_rate)
        .bool(request.offline)
        .bool(request.keyed)
        .opt_bytes(request.state)
        .str(&map_name)
        .str(&go_name)
        .str(&done_name)
        .u32(std::process::id());
    control.tell(setup);

    let fail = |reason: String| {
        process.kill();
        Err(reason)
    };
    let deadline = Instant::now() + LOAD_TIME;
    let ready = loop {
        let frame = {
            let inner = control.inner.lock().map_err(|_| "its helper failed".to_string())?;
            inner.replies.recv_timeout(Duration::from_millis(100))
        };
        match frame {
            Ok(frame) => break frame,
            Err(RecvTimeoutError::Timeout) if Instant::now() > deadline => {
                return fail("It took too long to load.".to_string());
            }
            Err(RecvTimeoutError::Timeout) if process.ended() => return fail("It crashed while loading.".to_string()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return fail("It crashed while loading.".to_string()),
        }
    };
    let Some((tag, mut r)) = Reader::new(&ready) else { return fail("Its helper gave a damaged answer.".into()) };
    if tag == wire::FAILED {
        return fail(r.str().unwrap_or_default());
    }
    let parsed = (|| {
        let info = wire::read_info(&mut r)?;
        Some((info, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?))
    })();
    let Some((info, warning, sidechain_input, has_editor, has_reader, can_switch_sidechain)) = parsed.filter(|_| tag == wire::READY) else {
        return fail("Its helper gave a damaged answer.".into());
    };
    let missed = Arc::new(AtomicU64::new(0));
    let watch = Watch { health: health.clone(), process: process.clone(), control: control.clone(), missed: missed.clone() };
    let plugin = RemotePlugin {
        info,
        mapping,
        go,
        done,
        process,
        control,
        health,
        has_editor,
        has_reader,
        can_switch_sidechain,
        sample_rate: request.sample_rate,
        offline: request.offline,
        sent: 0,
        late_since: None,
        missed,
        changes: [(0, 0.0, NOT_IN_BLOCK); MAX_CHANGES],
        change_count: 0,
        midi: [MidiEvent::default(); MAX_MIDI],
        midi_count: 0,
        flags: 0,
        transport: TransportBlock::default(),
    };
    Ok(Started { plugin, warning, sidechain_input, watch })
}

impl RemotePlugin {
    fn block(&self) -> *mut Block {
        self.mapping.block()
    }

    fn done_count(&self) -> u64 {
        // SAFETY: `done` is an atomic in the mapping, which lives as long as self.
        unsafe { (*self.block()).done.load(Acquire) }
    }

    /// Waits for the block handed over last, until `ms` milliseconds have
    /// passed. True once it is done.
    fn wait_for_block(&mut self, ms: u32) -> bool {
        let deadline = Instant::now() + Duration::from_millis(u64::from(ms));
        loop {
            if self.done_count() == self.sent {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            match shared::wait(self.done.raw(), self.process.handle, left) {
                // A "done" from an earlier block that was late may still be set.
                Woken::Event => {}
                Woken::Ended => {
                    self.health.store(CRASHED, Relaxed);
                    return false;
                }
                Woken::TimedOut => return self.done_count() == self.sent,
            }
        }
    }

    /// Runs one block in the helper. False if it gave nothing back in time.
    fn exchange(&mut self, io: &mut [Vec<f32>], key: Option<&[Vec<f32>]>, frames: usize) -> bool {
        if self.health.load(Relaxed) != RUNNING {
            return false;
        }
        let frames = frames.min(ld_engine::MAX_BLOCK).min(io.first().map_or(0, Vec::len));
        if let Some(since) = self.late_since {
            // Still on a block that came back too late to be heard.
            if !self.wait_for_block(0) {
                if since.elapsed() >= HUNG_AFTER && self.health.load(Relaxed) == RUNNING {
                    self.health.store(HUNG, Relaxed);
                }
                self.missed.fetch_add(1, Relaxed);
                return false;
            }
            self.late_since = None;
        }
        let block = self.block();
        // SAFETY: the helper is between blocks (`done == sent`), so the plain
        // fields are ours until `sequence` is raised.
        unsafe {
            let b = &mut *block;
            b.frames = frames as u32;
            b.flags = self.flags | if key.is_some() { KEYED } else { 0 };
            b.change_count = self.change_count as u32;
            b.changes[..self.change_count].copy_from_slice(&self.changes[..self.change_count]);
            b.midi_count = self.midi_count as u32;
            b.midi[..self.midi_count].copy_from_slice(&self.midi[..self.midi_count]);
            b.transport = self.transport;
            for (channel, data) in io.iter().take(2).enumerate() {
                b.audio[channel][..frames].copy_from_slice(&data[..frames]);
            }
            if let Some(key) = key {
                for (channel, data) in key.iter().take(2).enumerate() {
                    let n = frames.min(data.len());
                    b.audio[2 + channel][..n].copy_from_slice(&data[..n]);
                    b.audio[2 + channel][n..frames].fill(0.0);
                }
            }
        }
        // Switching the plugin off and on again takes it as long as a restart.
        let restarting = self.flags & (RESET | SIDECHAIN) != 0;
        self.change_count = 0;
        self.midi_count = 0;
        self.flags = 0;
        self.sent += 1;
        // SAFETY: an atomic in the mapping.
        unsafe { (*block).sequence.store(self.sent, Release) };
        self.go.set();

        let ms = if self.offline {
            OFFLINE_WAIT_MS
        } else if restarting {
            RESTART_WAIT_MS
        } else {
            let block_ms = (frames as u64 * 2000 / u64::from(self.sample_rate.max(1))) as u32;
            block_ms.max(LEAST_WAIT_MS)
        };
        if !self.wait_for_block(ms) {
            if self.health.load(Relaxed) == RUNNING {
                self.late_since = Some(Instant::now());
                if self.offline {
                    self.health.store(HUNG, Relaxed);
                }
            }
            return false;
        }
        // SAFETY: the helper finished the block, so the audio is ours to read.
        unsafe {
            let b = &*block;
            for (channel, data) in io.iter_mut().take(2).enumerate() {
                data[..frames].copy_from_slice(&b.audio[channel][..frames]);
            }
        }
        true
    }

    fn silence(io: &mut [Vec<f32>], frames: usize) {
        for channel in io.iter_mut() {
            let n = frames.min(channel.len());
            channel[..n].fill(0.0);
        }
    }

    fn queue(&mut self, offset: usize, message: [u8; 3]) {
        if self.midi_count < MAX_MIDI {
            self.midi[self.midi_count] = MidiEvent { offset: offset as u32, message };
            self.midi_count += 1;
        }
    }
}

impl Plugin for RemotePlugin {
    fn info(&self) -> &'static PluginInfo {
        self.info
    }

    /// The helper prepared it when it was loaded.
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize, _channels: usize) {}

    fn reset(&mut self) {
        self.flags |= RESET;
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        let Some(index) = self.info.params.iter().position(|p| p.id == id) else { return false };
        if self.change_count < MAX_CHANGES {
            self.changes[self.change_count] = (index as u32, value, NOT_IN_BLOCK);
            self.change_count += 1;
        }
        true
    }

    fn set_param_at(&mut self, offset: usize, index: usize, value: f32) -> bool {
        if index >= self.info.params.len() {
            return false;
        }
        if self.change_count < MAX_CHANGES {
            self.changes[self.change_count] = (index as u32, value, offset.min(ld_engine::MAX_BLOCK - 1) as u32);
            self.change_count += 1;
        }
        true
    }

    fn param(&self, _id: &str) -> Option<f32> {
        None
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        if !self.exchange(io, None, frames) {
            Self::silence(io, frames);
        }
    }

    fn process_with_sidechain(&mut self, io: &mut [Vec<f32>], sidechain: &[Vec<f32>], frames: usize) {
        if !self.exchange(io, Some(sidechain), frames) {
            Self::silence(io, frames);
        }
    }

    fn latency(&self) -> usize {
        // SAFETY: an atomic in the mapping.
        unsafe { (*self.block()).latency.load(Relaxed) as usize }
    }

    fn tail_samples(&self) -> usize {
        // SAFETY: an atomic in the mapping.
        unsafe { (*self.block()).tail.load(Relaxed) as usize }
    }

    fn restart_requested(&mut self) -> bool {
        // SAFETY: an atomic in the mapping.
        unsafe { (*self.block()).restart.swap(0, Relaxed) != 0 }
    }

    fn can_switch_sidechain(&self) -> bool {
        self.can_switch_sidechain
    }

    fn switch_sidechain(&mut self, on: bool) -> bool {
        self.flags = (self.flags & !SIDECHAIN_ON) | SIDECHAIN | if on { SIDECHAIN_ON } else { 0 };
        true
    }

    fn set_transport(&mut self, transport: &soundcraft_dsp::Transport) {
        self.transport = TransportBlock::from(transport);
        self.flags |= TRANSPORT;
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.queue(offset, [0x90, note, velocity.max(1)]);
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.queue(offset, [0x80, note, 0]);
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        self.queue(offset, msg);
    }

    fn all_notes_off(&mut self) {
        self.midi_count = 0;
        self.flags |= NOTES_OFF;
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        RemoteReader { control: self.control.clone() }.save_state()
    }

    fn load_state(&mut self, data: &[u8]) -> bool {
        RemoteReader { control: self.control.clone() }.restore_state(data)
    }

    fn editor(&mut self) -> Option<Box<dyn PluginEditor>> {
        self.has_editor.then(|| Box::new(RemoteEditor { control: self.control.clone() }) as Box<dyn PluginEditor>)
    }

    fn state_reader(&mut self) -> Option<Box<dyn PluginStateReader>> {
        self.has_reader.then(|| Box::new(RemoteReader { control: self.control.clone() }) as Box<dyn PluginStateReader>)
    }
}

impl Drop for RemotePlugin {
    fn drop(&mut self) {
        // Asked to leave, then made to if it does not.
        self.control.tell(Writer::new(wire::QUIT));
        if let Ok(mut inner) = self.control.inner.lock() {
            inner.input = None;
        }
        self.health.store(RETIRED, Relaxed);
        let process = self.process.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !process.ended() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !process.ended() {
                // SAFETY: the helper's own handle, kept open by `process`.
                unsafe { TerminateProcess(process.handle, 1) };
                process.kill();
            }
        });
    }
}

struct RemoteEditor {
    control: Arc<Control>,
}

/// Where Wren's window is, as left, top, right and bottom, if it is the one in
/// front, as it is when a plugin's window is asked for.
fn own_window_rect() -> Option<[i32; 4]> {
    // SAFETY: plain queries; a window that has gone just makes them fail.
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        if window.is_null() || process != GetCurrentProcessId() {
            return None;
        }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        (GetWindowRect(window, &mut r) != 0).then_some([r.left, r.top, r.right, r.bottom])
    }
}

impl PluginEditor for RemoteEditor {
    fn open(&mut self) -> Result<(), String> {
        // The helper's window may come to the front.
        // SAFETY: takes any process id.
        unsafe { AllowSetForegroundWindow(self.control.process.id) };
        // The window opens over Wren's, on the same screen.
        let over = own_window_rect();
        let request = |id| {
            let writer = Writer::new(wire::OPEN_WINDOW).u32(id).bool(over.is_some());
            let [left, top, right, bottom] = over.unwrap_or_default();
            writer.u32(left as u32).u32(top as u32).u32(right as u32).u32(bottom as u32)
        };
        match self.control.ask(request, WINDOW_TIME) {
            Some(Answer::Opened(None)) => {
                if let Ok(mut inner) = self.control.inner.lock() {
                    inner.window_open = true;
                }
                Ok(())
            }
            Some(Answer::Opened(Some(error))) => Err(error),
            _ if !self.control.alive() => Err("The plugin has stopped.".into()),
            _ => Err("The plugin did not open its window in time.".into()),
        }
    }

    fn close(&mut self) {
        self.control.tell(Writer::new(wire::CLOSE_WINDOW));
        if let Ok(mut inner) = self.control.inner.lock() {
            inner.window_open = false;
        }
    }

    fn is_open(&self) -> bool {
        self.control.drain();
        self.control.alive() && self.control.inner.lock().is_ok_and(|i| i.window_open)
    }

    fn idle(&mut self) -> Vec<(String, f32)> {
        self.control.drain();
        self.control.inner.lock().map(|mut i| std::mem::take(&mut i.edits)).unwrap_or_default()
    }

    fn state_changed(&mut self) -> bool {
        self.control.drain();
        self.control.inner.lock().is_ok_and(|mut i| std::mem::take(&mut i.state_changed))
    }

    fn set_param(&mut self, id: &str, value: f32) {
        self.control.tell(Writer::new(wire::SET_UI_PARAM).str(id).f32(value));
    }

    fn value_text(&mut self, id: &str, value: f32) -> Option<String> {
        match self.control.ask(|n| Writer::new(wire::VALUE_TEXT).u32(n).str(id).f32(value), Duration::from_secs(1)) {
            Some(Answer::Text(text)) => text,
            _ => None,
        }
    }
}

struct RemoteReader {
    control: Arc<Control>,
}

impl PluginStateReader for RemoteReader {
    fn save_state(&mut self) -> Option<Vec<u8>> {
        match self.control.ask(|id| Writer::new(wire::SAVE_STATE).u32(id), STATE_TIME)? {
            Answer::State(state) => state,
            _ => None,
        }
    }

    fn restore_state(&mut self, data: &[u8]) -> bool {
        matches!(
            self.control.ask(|id| Writer::new(wire::RESTORE_STATE).u32(id).bytes(data), STATE_TIME),
            Some(Answer::Done(true))
        )
    }
}
