//! Audio hardware: Windows audio (WASAPI) in shared mode through cpal, Windows
//! audio in exclusive mode through `exclusive.rs` (cpal has no exclusive mode),
//! or an ASIO driver through cpal in builds that include ASIO.
//!
//! The two differ in how input is opened. Windows input is a device of its own
//! and is added while output runs. An ASIO driver serves both directions at
//! once and calls their callbacks in the order the streams were made, so here
//! output is closed and made again after input: each buffer of input then
//! reaches the mix in the same cycle, not one buffer later.
//!
//! An ASIO driver also has settings of its own, in a control panel it draws
//! itself. Changing them there can make the driver ask to be started again,
//! which [`AudioIo::restart_requested`] passes on.

use crate::calibrate;
use crate::controller::{Controller, engine};
use crate::processor::{MAX_BLOCK, MAX_INPUT_CHANNELS, MonitorFeed, Processor};
use crate::record::{InputTap, LiveTake, RecordError, Recorder, Take, TakeRequest, compensated_start};
use crate::shared::Shared;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, SampleFormat, SizedSample, StreamConfig};
use ld_core::{InputRouting, TrackId};
use rtrb::{Consumer, RingBuffer};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Seconds of input the recorder can fall behind the device without loss.
const CAPTURE_QUEUE_SECONDS: usize = 10;
/// An ASIO driver set below this is asked for one of the preferred rates.
const LOWEST_ASIO_RATE: u32 = 44_100;
const PREFERRED_ASIO_RATES: [u32; 2] = [48_000, 44_100];

#[derive(Debug)]
pub enum DeviceError {
    NoDevice(String),
    Backend(String),
    UnsupportedFormat(String),
    NoAsioSupport,
    NoAsioDriverChosen,
    AsioDriverNotOpened(String),
    NoControlPanel,
    ControlPanelFailed(i32),
    /// Windows audio would not open in exclusive mode, and why.
    Exclusive(String),
    NoInput,
    AlreadyRecording,
    NotRecording,
    /// The engine did not accept a command, so the device has likely stopped.
    Unresponsive,
    /// Some of a calibration test was not recorded.
    LostInput,
    Record(RecordError),
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::NoDevice(what) => write!(f, "no {what} device found"),
            DeviceError::Backend(why) => write!(f, "audio device error: {why}"),
            DeviceError::UnsupportedFormat(format) => write!(f, "unsupported sample format {format}"),
            DeviceError::NoAsioSupport => write!(f, "this build of Wren has no ASIO support"),
            DeviceError::NoAsioDriverChosen => write!(f, "no ASIO driver is chosen"),
            DeviceError::AsioDriverNotOpened(name) => write!(
                f,
                "the ASIO driver \"{name}\" could not be opened. Check that its audio \
                 interface is connected and that no other program is using it"
            ),
            DeviceError::NoControlPanel => write!(f, "this ASIO driver has no control panel"),
            DeviceError::ControlPanelFailed(code) => {
                write!(f, "the driver could not open its control panel (ASIO error {code})")
            }
            DeviceError::Exclusive(why) => write!(f, "exclusive mode could not be used: {why}"),
            DeviceError::NoInput => write!(f, "no audio input is open"),
            DeviceError::AlreadyRecording => write!(f, "already recording"),
            DeviceError::NotRecording => write!(f, "not recording"),
            DeviceError::Unresponsive => write!(f, "the audio device is not responding"),
            DeviceError::LostInput => write!(f, "some of the input was lost, so nothing could be measured"),
            DeviceError::Record(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DeviceError {}

fn backend(e: cpal::Error) -> DeviceError {
    DeviceError::Backend(e.to_string())
}

fn name_of(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Unknown device".to_string())
}

/// Windows output devices.
pub fn output_device_names() -> Vec<String> {
    cpal::default_host()
        .output_devices()
        .map(|devices| devices.map(|d| name_of(&d)).collect())
        .unwrap_or_default()
}

/// Windows input devices.
pub fn input_device_names() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|devices| devices.map(|d| name_of(&d)).collect())
        .unwrap_or_default()
}

/// The Windows input that would be opened for `wanted`, which is not opened
/// to find out.
pub fn input_device_name(wanted: Option<&str>) -> Option<String> {
    pick_device(wanted, false).ok().map(|d| name_of(&d))
}

/// A name for an audio setup, made of what bears on when its recordings land.
/// Shared mode's buffers vary in size, so theirs is left out.
fn name_setup(asio: bool, exclusive: bool, output: &str, input: &str, rate: u32, frames: u32) -> String {
    if asio {
        format!("ASIO: {output}, {rate} Hz, {frames} samples")
    } else if exclusive {
        format!("Windows exclusive: {output} + {input}, {rate} Hz, {frames} samples")
    } else {
        format!("Windows: {output} + {input}, {rate} Hz")
    }
}

fn asio_host_id() -> Option<cpal::HostId> {
    cpal::available_hosts().into_iter().find(|id| id.name() == "ASIO")
}

/// Whether this build can use ASIO drivers.
pub fn asio_supported() -> bool {
    asio_host_id().is_some()
}

/// The installed ASIO drivers. None of them is loaded to make the list, so one
/// may still fail to open, e.g. if its interface is not connected.
pub fn asio_driver_names() -> Vec<String> {
    #[cfg(all(windows, feature = "asio"))]
    {
        asio_sys::Asio::new().driver_names()
    }
    #[cfg(not(all(windows, feature = "asio")))]
    {
        Vec::new()
    }
}

/// The named ASIO driver. There is no default and no stand-in: opening some
/// other driver could send sound somewhere the user is not expecting it.
fn pick_asio(wanted: Option<&str>) -> Result<cpal::Device, DeviceError> {
    let id = asio_host_id().ok_or(DeviceError::NoAsioSupport)?;
    let wanted = wanted.ok_or(DeviceError::NoAsioDriverChosen)?;
    let host = cpal::host_from_id(id).map_err(backend)?;
    // This loads each driver in turn until it reaches the wanted one, and
    // finds nothing while another ASIO stream is open.
    host.devices()
        .map_err(backend)?
        .find(|d| name_of(d) == wanted)
        .ok_or_else(|| DeviceError::AsioDriverNotOpened(wanted.to_string()))
}

/// The rate to run an ASIO driver at. The rate it is already set to is kept,
/// as that is the user's choice in the driver, unless it is too low for music
/// (ASIO4ALL has been seen idling at 8 kHz) or the driver does not say.
fn asio_rate(current: u32, supports: impl Fn(u32) -> bool) -> u32 {
    if current >= LOWEST_ASIO_RATE {
        return current;
    }
    let fallback = if current == 0 { PREFERRED_ASIO_RATES[0] } else { current };
    PREFERRED_ASIO_RATES.into_iter().find(|&rate| supports(rate)).unwrap_or(fallback)
}

/// What an ASIO driver's answer to being asked for its panel means.
#[cfg(any(test, all(windows, feature = "asio")))]
fn control_panel_result(code: i32) -> Result<(), DeviceError> {
    // ASIO's `ASE_OK`, `ASE_SUCCESS` and `ASE_NotPresent`.
    match code {
        0 | 0x3f48_47a0 => Ok(()),
        -1000 => Err(DeviceError::NoControlPanel),
        other => Err(DeviceError::ControlPanelFailed(other)),
    }
}

/// Asks the loaded ASIO driver to show its control panel.
#[cfg(all(windows, feature = "asio"))]
fn show_control_panel() -> Result<(), DeviceError> {
    // `asio-sys` builds and links the SDK but has no binding for this one
    // function, so it is declared here under the name the MSVC compiler gives
    // it. A wrong name would stop the build at the link step.
    unsafe extern "C" {
        #[link_name = "\u{1}?ASIOControlPanel@@YAJXZ"]
        fn asio_control_panel() -> std::ffi::c_long;
    }
    // SAFETY: the function takes nothing, and the SDK answers "not present" if
    // no driver is loaded.
    control_panel_result(unsafe { asio_control_panel() })
}

#[cfg(not(all(windows, feature = "asio")))]
fn show_control_panel() -> Result<(), DeviceError> {
    Err(DeviceError::NoAsioSupport)
}

/// The named Windows device, or the system default if it is absent or unnamed.
fn pick_device(wanted: Option<&str>, output: bool) -> Result<cpal::Device, DeviceError> {
    let host = cpal::default_host();
    if let Some(wanted) = wanted {
        let found = if output {
            host.output_devices().map_err(backend)?.find(|d| name_of(d) == wanted)
        } else {
            host.input_devices().map_err(backend)?.find(|d| name_of(d) == wanted)
        };
        if let Some(device) = found {
            return Ok(device);
        }
    }
    let default = if output { host.default_output_device() } else { host.default_input_device() };
    default.ok_or_else(|| DeviceError::NoDevice(if output { "output" } else { "input" }.into()))
}

/// What to play through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutputChoice<'a> {
    /// Windows audio in shared mode: the named device, or the system default.
    Windows(Option<&'a str>),
    /// Windows audio in exclusive mode, the named device or the system
    /// default, input included. `buffer` is in samples; `None` takes the
    /// device's usual period.
    Exclusive { device: Option<&'a str>, buffer: Option<u32> },
    /// An ASIO driver, which supplies the input as well. `buffer` is in
    /// samples; `None` keeps the size set in the driver.
    Asio { driver: Option<&'a str>, buffer: Option<u32> },
}

/// Problems reported by running streams.
#[derive(Default)]
struct Status {
    failed: AtomicBool,
    /// The failure is one that starting the device again should clear.
    restart: AtomicBool,
    message: Mutex<Option<String>>,
}

impl Status {
    fn report(&self, error: cpal::Error) {
        // These are warnings: the stream keeps running.
        let fatal = !matches!(
            error.kind(),
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
        );
        if fatal {
            if error.kind() == ErrorKind::StreamInvalidated {
                self.restart.store(true, Ordering::Release);
            }
            self.fail(error.to_string());
        }
    }

    fn fail(&self, why: String) {
        if let Ok(mut message) = self.message.lock() {
            *message = Some(why);
        }
        self.failed.store(true, Ordering::Release);
    }
}

/// A stream, kept open until it is dropped.
#[allow(dead_code, reason = "held only to be dropped")]
enum Running {
    Cpal(cpal::Stream),
    #[cfg(windows)]
    Exclusive(crate::exclusive::Stream),
}

struct Input {
    _stream: Running,
    name: String,
    sample_rate: u32,
    channels: usize,
    /// Absent while a recorder owns it.
    capture: Option<Consumer<f32>>,
}

pub struct RecordingResult {
    pub takes: Vec<Take>,
    /// Timeline position of each take's first sample; may be negative.
    pub start: f64,
    /// Where the playhead was when capture began. A loop that ends after it
    /// was played round while recording.
    pub played_from: f64,
    /// Rate of the recorded files.
    pub sample_rate: u32,
    pub dropped_frames: u64,
}

/// The engine's audio half, held here as well as by the output callback so that
/// an output stream can be closed and made again without losing it. Only one
/// output stream exists at a time, so the callback never has to wait for it.
type SharedProcessor = Arc<Mutex<Processor>>;

/// Open streams. Dropping this stops audio.
pub struct AudioIo {
    // The streams are declared first so that they close first.
    /// Absent only while it is being made again, or if that failed.
    output: Option<Running>,
    input: Option<Input>,
    processor: SharedProcessor,
    device: cpal::Device,
    format: SampleFormat,
    config: StreamConfig,
    asio: bool,
    /// In exclusive mode, the buffer asked for, if any.
    exclusive: Option<Option<u32>>,
    output_name: String,
    /// Something asked for that the driver would not do.
    note: Option<String>,
    shared: Arc<Shared>,
    status: Arc<Status>,
    recorder: Option<Recorder>,
}

fn build_output<T>(
    device: &cpal::Device,
    config: StreamConfig,
    processor: SharedProcessor,
    shared: Arc<Shared>,
    status: Arc<Status>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + cpal::FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let rate = f64::from(config.sample_rate);
    let mut left = vec![0.0_f32; MAX_BLOCK];
    let mut right = vec![0.0_f32; MAX_BLOCK];
    let convert = |v: f32| <T as cpal::FromSample<f32>>::from_sample_(v.clamp(-1.0, 1.0));
    device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let began = Instant::now();
            let time = info.timestamp();
            let latency = time.playback.duration_since(time.callback);
            shared.report_output_latency(latency);
            let frames = data.len() / channels;
            if frames > 0 {
                shared.buffer_frames.store(frames as u32, Relaxed);
            }
            let Ok(mut processor) = processor.try_lock() else {
                data.fill(T::EQUILIBRIUM);
                return;
            };
            for part in data.chunks_mut(MAX_BLOCK * channels) {
                let count = part.len() / channels;
                processor.process(&mut left[..count], &mut right[..count]);
                for ((frame, &l), &r) in part.chunks_exact_mut(channels).zip(&left).zip(&right) {
                    frame.fill(T::EQUILIBRIUM);
                    if channels == 1 {
                        frame[0] = convert((l + r) * 0.5);
                    } else {
                        frame[0] = convert(l);
                        frame[1] = convert(r);
                    }
                }
            }
            if frames > 0 {
                let available = frames as f64 / rate;
                let load = (began.elapsed().as_secs_f64() / available * 1000.0) as u32;
                shared.load_permille.store(load, Relaxed);
                shared.callbacks.fetch_add(1, Release);
            }
        },
        move |error| status.report(error),
        None,
    )
}

/// What the exclusive-mode output thread runs for each buffer the device asks
/// for: the engine, and the same measurements as a cpal callback.
#[cfg(windows)]
fn exclusive_render(processor: SharedProcessor, shared: Arc<Shared>, rate: u32) -> crate::exclusive::Render {
    Box::new(move |left: &mut [f32], right: &mut [f32]| {
        let began = Instant::now();
        let frames = left.len();
        match processor.try_lock() {
            Ok(mut processor) => {
                for (l, r) in left.chunks_mut(MAX_BLOCK).zip(right.chunks_mut(MAX_BLOCK)) {
                    processor.process(l, r);
                }
            }
            Err(_) => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
        if frames > 0 {
            shared.buffer_frames.store(frames as u32, Relaxed);
            let available = frames as f64 / f64::from(rate.max(1));
            let load = (began.elapsed().as_secs_f64() / available * 1000.0) as u32;
            shared.load_permille.store(load, Relaxed);
            shared.callbacks.fetch_add(1, Release);
        }
    })
}

/// The Windows endpoint id of a device, which the exclusive-mode code opens it by.
#[cfg(windows)]
fn endpoint_id(device: &cpal::Device) -> Result<String, DeviceError> {
    Ok(device.id().map_err(backend)?.id().to_string())
}

fn build_input<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut tap: InputTap,
    shared: Arc<Shared>,
    status: Arc<Status>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    device.build_input_stream(
        config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let time = info.timestamp();
            let latency = time.callback.duration_since(time.capture);
            shared.report_input_latency(latency);
            tap.push(data);
        },
        move |error| status.report(error),
        None,
    )
}

/// Calls a stream builder with the Rust type matching the device's format.
macro_rules! for_sample_format {
    ($format:expr, $build:ident ( $($arg:expr),* )) => {
        match $format {
            SampleFormat::F32 => $build::<f32>($($arg),*),
            SampleFormat::F64 => $build::<f64>($($arg),*),
            SampleFormat::I16 => $build::<i16>($($arg),*),
            SampleFormat::I24 => $build::<cpal::I24>($($arg),*),
            SampleFormat::I32 => $build::<i32>($($arg),*),
            SampleFormat::U8 => $build::<u8>($($arg),*),
            SampleFormat::U16 => $build::<u16>($($arg),*),
            other => return Err(DeviceError::UnsupportedFormat(other.to_string())),
        }
        .map_err(backend)
    };
}

/// Makes and starts an output stream.
fn start_output(
    device: &cpal::Device,
    format: SampleFormat,
    config: StreamConfig,
    processor: &SharedProcessor,
    shared: &Arc<Shared>,
    status: &Arc<Status>,
) -> Result<Running, DeviceError> {
    let stream = for_sample_format!(
        format,
        build_output(device, config, processor.clone(), shared.clone(), status.clone())
    )?;
    stream.play().map_err(backend)?;
    Ok(Running::Cpal(stream))
}

impl AudioIo {
    /// Opens Windows audio in exclusive mode. The engine runs at the rate the
    /// device agreed to.
    #[cfg(windows)]
    fn open_exclusive(name: Option<&str>, buffer: Option<u32>) -> Result<(AudioIo, Controller), DeviceError> {
        let device = pick_device(name, true)?;
        let status = Arc::new(Status::default());
        let failed = status.clone();
        let pending = crate::exclusive::open(endpoint_id(&device)?, false, Vec::new(), u16::MAX, buffer, Box::new(move |why| failed.fail(why)))
            .map_err(DeviceError::Exclusive)?;
        let negotiated = pending.negotiated.clone();
        let (controller, processor) = engine(negotiated.rate);
        let processor = Arc::new(Mutex::new(processor));
        let shared = controller.shared().clone();
        shared.report_output_latency(Duration::from_nanos(negotiated.latency_ns));
        shared.buffer_frames.store(negotiated.frames as u32, Relaxed);
        let stream = pending
            .play(exclusive_render(processor.clone(), shared.clone(), negotiated.rate))
            .map_err(DeviceError::Exclusive)?;
        let config = StreamConfig {
            channels: negotiated.channels as u16,
            sample_rate: negotiated.rate,
            buffer_size: BufferSize::Fixed(negotiated.frames as u32),
        };
        let io = AudioIo {
            output: Some(Running::Exclusive(stream)),
            input: None,
            output_name: name_of(&device),
            processor,
            device,
            format: SampleFormat::F32,
            config,
            asio: false,
            exclusive: Some(buffer),
            note: negotiated.note,
            shared,
            status,
            recorder: None,
        };
        Ok((io, controller))
    }

    #[cfg(not(windows))]
    fn open_exclusive(_name: Option<&str>, _buffer: Option<u32>) -> Result<(AudioIo, Controller), DeviceError> {
        Err(DeviceError::Exclusive("it is only available on Windows".to_string()))
    }

    /// Starts playback and returns the controller for its engine.
    pub fn open(choice: OutputChoice<'_>) -> Result<(AudioIo, Controller), DeviceError> {
        let (device, asio, buffer) = match choice {
            OutputChoice::Windows(name) => (pick_device(name, true)?, false, None),
            OutputChoice::Asio { driver, buffer } => (pick_asio(driver)?, true, buffer),
            OutputChoice::Exclusive { device, buffer } => return AudioIo::open_exclusive(device, buffer),
        };
        let supported = device.default_output_config().map_err(backend)?;
        let mut config = supported.config();
        if asio {
            config.sample_rate = asio_rate(config.sample_rate, |rate| {
                device.supported_output_configs().is_ok_and(|mut ranges| {
                    ranges.any(|r| (r.min_sample_rate()..=r.max_sample_rate()).contains(&rate))
                })
            });
        }
        let format = supported.sample_format();
        let (controller, processor) = engine(config.sample_rate);
        let processor = Arc::new(Mutex::new(processor));
        let shared = controller.shared().clone();
        let status = Arc::new(Status::default());
        let start = |config| start_output(&device, format, config, &processor, &shared, &status);

        let mut note = None;
        let mut started = None;
        if let Some(frames) = buffer {
            let fixed = StreamConfig { buffer_size: BufferSize::Fixed(frames), ..config };
            match start(fixed) {
                Ok(stream) => {
                    config = fixed;
                    started = Some(stream);
                }
                Err(e) => {
                    note = Some(format!(
                        "The driver did not accept a buffer of {frames} samples, so its own \
                         setting is used ({e})"
                    ));
                }
            }
        }
        let stream = match started {
            Some(stream) => stream,
            None => start(config)?,
        };

        let io = AudioIo {
            output: Some(stream),
            input: None,
            output_name: name_of(&device),
            processor,
            device,
            format,
            config,
            asio,
            exclusive: None,
            note,
            shared,
            status,
            recorder: None,
        };
        Ok((io, controller))
    }

    pub fn output_name(&self) -> &str {
        &self.output_name
    }

    pub fn is_asio(&self) -> bool {
        self.asio
    }

    /// Whether Windows audio runs in exclusive mode.
    pub fn is_exclusive(&self) -> bool {
        self.exclusive.is_some()
    }

    /// Shows the control panel of the running ASIO driver. The driver draws
    /// the window; some return at once and some only when it is closed. Call
    /// this on the thread that opened the device, as the driver was loaded
    /// there.
    pub fn open_control_panel(&self) -> Result<(), DeviceError> {
        // Without a stream the driver is not loaded.
        if !self.asio || (self.output.is_none() && self.input.is_none()) {
            return Err(DeviceError::Unresponsive);
        }
        show_control_panel()
    }

    /// Whether the ASIO driver has asked to be started again, as it may after
    /// its settings are changed. [`failure`](Self::failure) is set as well,
    /// because the streams are no longer valid.
    pub fn restart_requested(&self) -> bool {
        self.asio && self.status.restart.load(Ordering::Acquire)
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    /// A message if a stream has stopped working.
    pub fn failure(&self) -> Option<String> {
        if !self.status.failed.load(Ordering::Acquire) {
            return None;
        }
        self.status.message.lock().ok().and_then(|m| m.clone())
    }

    /// `(name, sample rate, channels)` of the open input.
    pub fn input_info(&self) -> Option<(&str, u32, usize)> {
        self.input.as_ref().map(|i| (i.name.as_str(), i.sample_rate, i.channels))
    }

    /// A name for the setup in use: a delay measured on it holds for this one
    /// and no other. `input` stands for the input while none is open.
    pub fn setup_name(&self, input: &str) -> String {
        let input = self.input.as_ref().map_or(input, |i| i.name.as_str());
        let frames = self.shared.buffer_frames();
        name_setup(self.asio, self.is_exclusive(), &self.output_name, input, self.config.sample_rate, frames)
    }

    /// Monitoring needs both devices to run at the same rate.
    pub fn can_monitor(&self) -> bool {
        self.input.as_ref().is_some_and(|i| i.sample_rate == self.config.sample_rate)
    }

    /// Opens an input. With ASIO it is the driver's own, whatever `name` says,
    /// and sound stops for a moment while the driver is set up again.
    pub fn open_input(&mut self, controller: &mut Controller, name: Option<&str>) -> Result<(), DeviceError> {
        if self.recorder.is_some() {
            return Err(DeviceError::AlreadyRecording);
        }
        self.close_input(controller);
        let (input, feed) = if self.asio {
            // Input has to be made before output; see the top of this file.
            self.output = None;
            let device = self.device.clone();
            let input = self.make_input(&device);
            let restarted = self.restart_output();
            match (input, restarted) {
                (Ok(made), Ok(())) => made,
                (Err(e), Ok(())) => return Err(e),
                (made, Err(_)) => {
                    // Try again without the input, so that there is still sound.
                    drop(made);
                    if let Err(e) = self.restart_output() {
                        self.status.fail(e.to_string());
                        return Err(e);
                    }
                    return Err(DeviceError::Backend(
                        "the driver would not run input and output together".to_string(),
                    ));
                }
            }
        } else if self.exclusive.is_some() {
            self.make_exclusive_input(&pick_device(name, false)?)?
        } else {
            self.make_input(&pick_device(name, false)?)?
        };
        if !controller.set_monitor(feed) {
            return Err(DeviceError::Unresponsive);
        }
        self.input = Some(input);
        Ok(())
    }

    /// Makes and starts an input stream, and the feed that carries it into the
    /// mix if the rates allow.
    fn make_input(&self, device: &cpal::Device) -> Result<(Input, Option<MonitorFeed>), DeviceError> {
        let supported = device.default_input_config().map_err(backend)?;
        let mut config = supported.config();
        if self.asio {
            // One driver, so one rate and one buffer size. Large interfaces may
            // have more inputs than the engine carries; the first ones are used.
            config.sample_rate = self.config.sample_rate;
            config.buffer_size = self.config.buffer_size;
            config.channels = config.channels.min(MAX_INPUT_CHANNELS as u16);
        }
        let channels = usize::from(config.channels);
        if channels == 0 || channels > MAX_INPUT_CHANNELS {
            return Err(DeviceError::Backend(format!("input has {channels} channels")));
        }
        let (capture_tx, capture_rx) =
            RingBuffer::new(config.sample_rate as usize * channels * CAPTURE_QUEUE_SECONDS);
        let (monitor_tx, monitor_rx) = RingBuffer::new(MAX_BLOCK * 16 * channels);
        let tap = InputTap::new(channels, capture_tx, monitor_tx, self.shared.clone());
        let stream = for_sample_format!(
            supported.sample_format(),
            build_input(device, config, tap, self.shared.clone(), self.status.clone())
        )?;
        stream.play().map_err(backend)?;
        let feed = (config.sample_rate == self.config.sample_rate).then(|| {
            let feed = MonitorFeed::new(monitor_rx, channels);
            if self.asio { feed.same_clock() } else { feed }
        });
        let input = Input {
            _stream: Running::Cpal(stream),
            name: name_of(device),
            sample_rate: config.sample_rate,
            channels,
            capture: Some(capture_rx),
        };
        Ok((input, feed))
    }

    /// An input in exclusive mode, at the output's rate if the device has it.
    #[cfg(windows)]
    fn make_exclusive_input(&self, device: &cpal::Device) -> Result<(Input, Option<MonitorFeed>), DeviceError> {
        let failed = self.status.clone();
        let buffer = self.exclusive.flatten();
        let pending = crate::exclusive::open(
            endpoint_id(device)?,
            true,
            vec![self.config.sample_rate],
            MAX_INPUT_CHANNELS as u16,
            buffer,
            Box::new(move |why| failed.fail(why)),
        )
        .map_err(DeviceError::Exclusive)?;
        let negotiated = pending.negotiated.clone();
        let (rate, channels) = (negotiated.rate, negotiated.channels);
        let (capture_tx, capture_rx) = RingBuffer::new(rate as usize * channels * CAPTURE_QUEUE_SECONDS);
        let (monitor_tx, monitor_rx) = RingBuffer::new(MAX_BLOCK * 16 * channels);
        let mut tap = InputTap::new(channels, capture_tx, monitor_tx, self.shared.clone());
        self.shared.report_input_latency(Duration::from_nanos(negotiated.latency_ns));
        let stream = pending
            .record(Box::new(move |data: &[f32]| tap.push(data)))
            .map_err(DeviceError::Exclusive)?;
        let feed = (rate == self.config.sample_rate).then(|| MonitorFeed::new(monitor_rx, channels));
        let input = Input {
            _stream: Running::Exclusive(stream),
            name: name_of(device),
            sample_rate: rate,
            channels,
            capture: Some(capture_rx),
        };
        Ok((input, feed))
    }

    #[cfg(not(windows))]
    fn make_exclusive_input(&self, _device: &cpal::Device) -> Result<(Input, Option<MonitorFeed>), DeviceError> {
        Err(DeviceError::Exclusive("it is only available on Windows".to_string()))
    }

    fn restart_output(&mut self) -> Result<(), DeviceError> {
        self.output = Some(start_output(
            &self.device,
            self.format,
            self.config,
            &self.processor,
            &self.shared,
            &self.status,
        )?);
        Ok(())
    }

    /// Releases the input device. Has no effect while recording.
    pub fn close_input(&mut self, controller: &mut Controller) {
        if self.recorder.is_some() || self.input.is_none() {
            return;
        }
        controller.set_monitor(None);
        self.input = None;
        self.shared.input_latency_ns.store(0, Relaxed);
        if self.asio {
            // The driver keeps its input buffers while any stream is open, so
            // it is closed completely and reopened for output only.
            self.output = None;
            if let Err(e) = self.restart_output() {
                self.status.fail(e.to_string());
            }
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// Starts the transport and records the requested takes.
    pub fn start_recording(&mut self, controller: &mut Controller, takes: Vec<TakeRequest>) -> Result<(), DeviceError> {
        if self.recorder.is_some() {
            return Err(DeviceError::AlreadyRecording);
        }
        let input = self.input.as_mut().ok_or(DeviceError::NoInput)?;
        let ring = input.capture.take().ok_or(DeviceError::NoInput)?;
        let recorder = match Recorder::start(ring, input.channels, input.sample_rate, takes, self.shared.clone()) {
            Ok(recorder) => recorder,
            Err((ring, error)) => {
                input.capture = Some(ring);
                return Err(DeviceError::Record(error));
            }
        };
        if !controller.record() {
            input.capture = recorder.finish().0;
            return Err(DeviceError::Unresponsive);
        }
        self.recorder = Some(recorder);
        Ok(())
    }

    /// The takes being recorded, to be drawn while they are. None when nothing
    /// records.
    pub fn live_takes(&self) -> &[LiveTake] {
        self.recorder.as_ref().map_or(&[], Recorder::live)
    }

    /// Where on the timeline the first sample of the running recording belongs,
    /// as far as can be told while it runs. Nothing before capturing starts.
    pub fn recording_start(&self, manual_offset: f64) -> Option<f64> {
        self.recorder.as_ref()?;
        let capturing = self.shared.capturing.load(Acquire);
        capturing.then(|| self.placed(manual_offset, self.plugin_delay()).0)
    }

    /// The performer also plays along to audio that plugins have delayed.
    fn plugin_delay(&self) -> f64 {
        self.shared.plugin_latency() as f64 / f64::from(self.config.sample_rate)
    }

    /// Where the recording's first sample belongs, and where playing was when
    /// it was captured, both in seconds.
    fn placed(&self, manual_offset: f64, plugin_delay: f64) -> (f64, f64) {
        let (input_latency, device_latency) = self.shared.latency();
        let output_latency = device_latency + plugin_delay;
        let began = self.shared.capture_start_ns.load(Acquire);
        let first = self.shared.first_input_ns.load(Acquire);
        let delay = first.saturating_sub(began) as f64 * 1.0e-9;
        let position = self.shared.capture_start.load(Acquire) as f64 / f64::from(self.config.sample_rate);
        (compensated_start(position, delay, input_latency, output_latency, manual_offset), position)
    }

    /// Stops the transport and finishes the files.
    pub fn stop_recording(&mut self, controller: &mut Controller, manual_offset: f64) -> Result<RecordingResult, DeviceError> {
        self.finish_recording(controller, manual_offset, self.plugin_delay())
    }

    /// Starts a calibration test: records one input from the start of the
    /// timeline into `path`. The engine must be in calibration mode (see
    /// [`Controller::set_calibrating`]), so that it plays the test clicks.
    pub fn start_test(&mut self, controller: &mut Controller, channel: u16, path: PathBuf) -> Result<(), DeviceError> {
        controller.seek(0.0);
        let take = TakeRequest { track: TrackId(0), routing: InputRouting::Mono { channel }, path };
        self.start_recording(controller, vec![take])
    }

    /// Ends a test once the playhead has passed [`calibrate::SECONDS`], and
    /// gives the delay in seconds that the driver's figures leave out, or
    /// `None` if the clicks did not come back.
    pub fn finish_test(&mut self, controller: &mut Controller) -> Result<Option<f64>, DeviceError> {
        // The clicks pass no plugin.
        let result = self.finish_recording(controller, 0.0, 0.0)?;
        if result.dropped_frames > 0 {
            return Err(DeviceError::LostInput);
        }
        calibrate::heard(&result.takes, result.start).map_err(|e| DeviceError::Record(RecordError::File(e)))
    }

    fn finish_recording(
        &mut self,
        controller: &mut Controller,
        manual_offset: f64,
        plugin_delay: f64,
    ) -> Result<RecordingResult, DeviceError> {
        let recorder = self.recorder.take().ok_or(DeviceError::NotRecording)?;
        controller.stop();
        let (ring, takes) = recorder.finish();
        // Covers a device that never processed the stop command.
        self.shared.capturing.store(false, Release);

        let own_rate = self.config.sample_rate;
        let (start, position) = self.placed(manual_offset, plugin_delay);

        let sample_rate = match &mut self.input {
            Some(input) => {
                input.capture = ring;
                input.sample_rate
            }
            None => own_rate,
        };
        Ok(RecordingResult {
            takes: takes.map_err(DeviceError::Record)?,
            start,
            played_from: position,
            sample_rate,
            dropped_frames: self.shared.dropped_frames.load(Relaxed),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_driver_that_wants_a_restart_is_marked_for_one() {
        let status = Status::default();
        let marks = || (status.failed.load(Acquire), status.restart.load(Acquire));
        status.report(cpal::Error::new(ErrorKind::Xrun));
        assert_eq!(marks(), (false, false));
        status.report(cpal::Error::new(ErrorKind::DeviceNotAvailable));
        assert_eq!(marks(), (true, false));
        status.report(cpal::Error::new(ErrorKind::StreamInvalidated));
        assert_eq!(marks(), (true, true));
    }

    #[test]
    fn a_setup_is_named_by_what_bears_on_its_delay() {
        let name = |asio, exclusive, frames| name_setup(asio, exclusive, "Out", "In", 48_000, frames);
        assert_eq!(name(true, false, 128), "ASIO: Out, 48000 Hz, 128 samples");
        assert_eq!(name(false, true, 144), "Windows exclusive: Out + In, 48000 Hz, 144 samples");
        assert_eq!(name(false, false, 480), "Windows: Out + In, 48000 Hz");
        assert_eq!(name(false, false, 441), name(false, false, 480));
    }

    #[test]
    fn control_panel_results_are_told_apart() {
        assert!(control_panel_result(0).is_ok());
        assert!(control_panel_result(0x3f48_47a0).is_ok());
        assert!(matches!(control_panel_result(-1000), Err(DeviceError::NoControlPanel)));
        assert!(matches!(control_panel_result(-999), Err(DeviceError::ControlPanelFailed(-999))));
    }

    #[test]
    fn an_asio_driver_keeps_its_rate_unless_it_is_too_low() {
        assert_eq!(asio_rate(96_000, |_| true), 96_000);
        assert_eq!(asio_rate(44_100, |_| true), 44_100);
        assert_eq!(asio_rate(8_000, |_| true), 48_000);
        assert_eq!(asio_rate(8_000, |rate| rate == 44_100), 44_100);
        assert_eq!(asio_rate(32_000, |_| false), 32_000, "better than refusing to run");
        assert_eq!(asio_rate(0, |_| false), 48_000);
    }
}
