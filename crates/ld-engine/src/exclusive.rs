//! Windows audio (WASAPI) in exclusive mode, which cpal does not offer.
//!
//! In exclusive mode Wren has the device to itself: nothing else is mixed in,
//! the device runs at Wren's rate and format, and its buffer can be as small as
//! the driver allows. Other programs fall silent on that device meanwhile.
//!
//! Each stream runs on a thread of its own, woken by the device whenever a
//! buffer is due. The thread first agrees on a format with Windows and says
//! what it got, then waits for the code that makes or takes the sound, so the
//! engine can be made at the rate the device runs at.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioCaptureClient,
    IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};
use windows::core::{GUID, HSTRING, w};

const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const SUBTYPE_PCM: GUID = GUID::from_u128(0x0000_0001_0000_0010_8000_00aa_0038_9b71);
const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);
/// Front left and front right.
const STEREO_MASK: u32 = 0x3;
/// How long the thread waits for the device before looking whether it should
/// stop, in milliseconds.
const WAKE_MS: u32 = 200;
/// Rates tried after the ones asked for and the device's own.
const COMMON_RATES: [u32; 2] = [48_000, 44_100];

/// How samples are stored in the device's buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sample {
    F32,
    I16,
    /// Three bytes.
    I24,
    /// Four bytes. Devices with 24 bits in 32 take this too, as the top bits.
    I32,
}

impl Sample {
    pub(crate) fn bytes(self) -> usize {
        match self {
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::F32 | Sample::I32 => 4,
        }
    }

    /// Writes one sample at the start of `out`.
    pub(crate) fn write(self, out: &mut [u8], value: f32) {
        let v = if value.is_finite() { value.clamp(-1.0, 1.0) } else { 0.0 };
        match self {
            Sample::F32 => out[..4].copy_from_slice(&v.to_le_bytes()),
            Sample::I16 => out[..2].copy_from_slice(&((v * 32_767.0).round() as i16).to_le_bytes()),
            Sample::I24 => out[..3].copy_from_slice(&((f64::from(v) * 8_388_607.0).round() as i32).to_le_bytes()[..3]),
            Sample::I32 => out[..4].copy_from_slice(&((f64::from(v) * 2_147_483_647.0).round() as i32).to_le_bytes()),
        }
    }

    /// Reads one sample from the start of `from`.
    pub(crate) fn read(self, from: &[u8]) -> f32 {
        match self {
            Sample::F32 => f32::from_le_bytes([from[0], from[1], from[2], from[3]]),
            Sample::I16 => f32::from(i16::from_le_bytes([from[0], from[1]])) / 32_768.0,
            // Shifted up so that the sign comes along, then back.
            Sample::I24 => (i32::from_le_bytes([0, from[0], from[1], from[2]]) >> 8) as f32 / 8_388_608.0,
            Sample::I32 => (f64::from(i32::from_le_bytes([from[0], from[1], from[2], from[3]])) / 2_147_483_648.0) as f32,
        }
    }
}

/// A format to ask the device for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub rate: u32,
    pub channels: u16,
    pub sample: Sample,
    /// Bits that carry sound: 24 for a 24-bit device that stores 32.
    pub valid_bits: u16,
}

impl Format {
    fn frame_bytes(self) -> usize {
        self.sample.bytes() * usize::from(self.channels)
    }

    fn wave(self, mask: u32) -> WAVEFORMATEXTENSIBLE {
        let bits = (self.sample.bytes() * 8) as u16;
        let block = self.frame_bytes() as u16;
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE,
                nChannels: self.channels,
                nSamplesPerSec: self.rate,
                nAvgBytesPerSec: self.rate * u32::from(block),
                nBlockAlign: block,
                wBitsPerSample: bits,
                cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: self.valid_bits },
            dwChannelMask: mask,
            SubFormat: if self.sample == Sample::F32 { SUBTYPE_FLOAT } else { SUBTYPE_PCM },
        }
    }
}

/// The formats to try, best first: each rate in turn, and for each the channel
/// counts, and for each the sample types from the most to the least exact.
pub(crate) fn candidates(rates: &[u32], channels: &[u16]) -> Vec<Format> {
    let mut seen_rates: Vec<u32> = Vec::new();
    let mut seen_channels: Vec<u16> = Vec::new();
    for &r in rates.iter().filter(|&&r| r > 0) {
        if !seen_rates.contains(&r) {
            seen_rates.push(r);
        }
    }
    for &c in channels.iter().filter(|&&c| c > 0) {
        if !seen_channels.contains(&c) {
            seen_channels.push(c);
        }
    }
    let samples = [
        (Sample::F32, 32),
        (Sample::I32, 32),
        (Sample::I32, 24),
        (Sample::I24, 24),
        (Sample::I16, 16),
    ];
    let mut list = Vec::new();
    for &rate in &seen_rates {
        for &channels in &seen_channels {
            for (sample, valid_bits) in samples {
                list.push(Format { rate, channels, sample, valid_bits });
            }
        }
    }
    list
}

/// One device period, in the 100-nanosecond units Windows counts in.
pub(crate) fn period_of(frames: u32, rate: u32) -> i64 {
    let rate = i64::from(rate.max(1));
    (10_000_000 * i64::from(frames) + rate / 2) / rate
}

/// What the device runs at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Negotiated {
    pub rate: u32,
    pub channels: usize,
    /// Frames in each buffer the device asks for or gives.
    pub frames: usize,
    /// From the moment a buffer is handed over to when it is heard, or from
    /// when it was recorded to when it is handed over.
    pub latency_ns: u64,
    /// Something asked for that the device would not do.
    pub note: Option<String>,
}

/// Fills a block of the given length, left and right.
pub(crate) type Render = Box<dyn FnMut(&mut [f32], &mut [f32]) + Send>;
/// Takes interleaved recorded frames.
pub(crate) type Capture = Box<dyn FnMut(&[f32]) + Send>;
/// Told why a running stream stopped.
pub(crate) type Fail = Box<dyn Fn(String) + Send>;

enum Job {
    Render(Render),
    Capture(Capture),
}

/// A running stream. Dropping it stops the stream and releases the device.
pub(crate) struct Stream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A device opened and set up, waiting for what to play or where to put what
/// it records.
pub(crate) struct Pending {
    pub negotiated: Negotiated,
    jobs: SyncSender<Job>,
    started: Receiver<Result<(), String>>,
    stream: Stream,
}

impl Pending {
    pub(crate) fn play(self, render: Render) -> Result<Stream, String> {
        self.start(Job::Render(render))
    }

    pub(crate) fn record(self, capture: Capture) -> Result<Stream, String> {
        self.start(Job::Capture(capture))
    }

    fn start(self, job: Job) -> Result<Stream, String> {
        self.jobs.send(job).map_err(|_| "the audio thread ended".to_string())?;
        match self.started.recv() {
            Ok(Ok(())) => Ok(self.stream),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the audio thread ended".to_string()),
        }
    }
}

/// Opens the device with this Windows endpoint id (as cpal reports it) in
/// exclusive mode. `rates` are tried first, in order, and no format with more
/// than `max_channels` is taken. `buffer` is in frames; `None` takes the
/// device's usual period.
pub(crate) fn open(
    id: String,
    capture: bool,
    rates: Vec<u32>,
    max_channels: u16,
    buffer: Option<u32>,
    fail: Fail,
) -> Result<Pending, String> {
    let (ready_tx, ready) = sync_channel(1);
    let (jobs, jobs_rx) = sync_channel(1);
    let (started_tx, started) = sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let name = if capture { "wren-exclusive-input" } else { "wren-exclusive-output" };
    let thread = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // SAFETY: COM is set up for this thread and torn down at its end;
            // everything below uses only objects made on it.
            unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    let _ = ready_tx.send(Err("Windows audio could not be started".to_string()));
                    return;
                }
                let wanted = Wanted { capture, rates: &rates, max_channels, buffer };
                run(&id, &wanted, &ready_tx, &jobs_rx, &started_tx, &thread_stop, &fail);
                CoUninitialize();
            }
        })
        .map_err(|e| e.to_string())?;
    let stream = Stream { stop, thread: Some(thread) };
    match ready.recv() {
        Ok(Ok(negotiated)) => Ok(Pending { negotiated, jobs, started, stream }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("the audio thread ended".to_string()),
    }
}

/// What a Windows error means to the user.
fn explain(e: &windows::core::Error) -> String {
    match e.code() {
        AUDCLNT_E_DEVICE_IN_USE => "another program is using the device".to_string(),
        AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => {
            "the device does not allow exclusive mode (see its Advanced tab in the Windows sound settings)".to_string()
        }
        AUDCLNT_E_DEVICE_INVALIDATED => "the device was unplugged or changed".to_string(),
        _ => e.message().to_string(),
    }
}

/// What a stream is opened for.
#[derive(Clone, Copy)]
struct Wanted<'a> {
    capture: bool,
    rates: &'a [u32],
    max_channels: u16,
    buffer: Option<u32>,
}

struct Setup {
    client: IAudioClient,
    event: HANDLE,
    format: Format,
    negotiated: Negotiated,
}

/// The device's own rate, channel count and channel layout.
unsafe fn mix_format(client: &IAudioClient) -> windows::core::Result<(u32, u16, u32)> {
    unsafe {
        let mix = client.GetMixFormat()?;
        let rate = (*mix).nSamplesPerSec;
        let channels = (*mix).nChannels;
        let mask = if (*mix).wFormatTag == WAVE_FORMAT_EXTENSIBLE {
            (*mix.cast::<WAVEFORMATEXTENSIBLE>()).dwChannelMask
        } else {
            0
        };
        CoTaskMemFree(Some(mix.cast()));
        Ok((rate, channels, mask))
    }
}

unsafe fn set_up(device: &IMMDevice, wanted: &Wanted<'_>) -> Result<Setup, String> {
    let Wanted { capture, rates, max_channels, buffer } = *wanted;
    unsafe {
        let activate = || device.Activate::<IAudioClient>(CLSCTX_ALL, None).map_err(|e| explain(&e));
        let mut client = activate()?;
        let (mix_rate, mix_channels, mix_mask) = mix_format(&client).map_err(|e| explain(&e))?;
        let mut all_rates = rates.to_vec();
        all_rates.push(mix_rate);
        all_rates.extend(COMMON_RATES);
        let channel_order: &[u16] = if capture { &[mix_channels, 2, 1] } else { &[2, mix_channels] };
        let mask_for = |channels: u16| match channels {
            c if c == mix_channels && mix_mask != 0 => mix_mask,
            2 => STEREO_MASK,
            1 => 0x4,
            _ => 0,
        };
        let format = candidates(&all_rates, channel_order)
            .into_iter()
            .filter(|f| f.channels <= max_channels)
            .find(|f| {
                let wave = f.wave(mask_for(f.channels));
                client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &wave.Format, None).is_ok()
            })
            .ok_or("the device offers no format Wren can use in exclusive mode")?;
        let wave = format.wave(mask_for(format.channels));

        let (mut default_period, mut minimum_period) = (0_i64, 0_i64);
        client
            .GetDevicePeriod(Some(&mut default_period), Some(&mut minimum_period))
            .map_err(|e| explain(&e))?;
        let init = |client: &IAudioClient, period: i64| {
            client.Initialize(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                period,
                period,
                &wave.Format,
                None,
            )
        };
        let mut note = None;
        let wanted = buffer.map_or(default_period, |frames| period_of(frames, format.rate).max(minimum_period));
        let mut result = init(&client, wanted);
        // The device rounds the buffer to its own steps, and says how big
        // the nearest one is: the client is made again with that.
        if let Err(e) = &result {
            if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED {
                let frames = client.GetBufferSize().map_err(|e| explain(&e))?;
                client = activate()?;
                result = init(&client, period_of(frames, format.rate));
            }
        }
        if let (Err(e), Some(frames)) = (&result, buffer) {
            if e.code() != AUDCLNT_E_DEVICE_IN_USE && e.code() != AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
                note = Some(format!(
                    "The device did not accept a buffer of {frames} samples, so its usual one is used ({})",
                    explain(e)
                ));
                client = activate()?;
                result = init(&client, default_period);
            }
        }
        result.map_err(|e| explain(&e))?;

        let event = CreateEventW(None, false, false, None).map_err(|e| explain(&e))?;
        if let Err(e) = client.SetEventHandle(event) {
            let _ = CloseHandle(event);
            return Err(explain(&e));
        }
        let frames = client.GetBufferSize().map_err(|e| explain(&e))? as usize;
        if let (Some(asked), None) = (buffer, &note) {
            if asked as usize != frames {
                note = Some(format!("The device takes buffers of {frames} samples, the nearest it has to {asked}."));
            }
        }
        let stream_latency = client.GetStreamLatency().unwrap_or(0).max(0) as u64 * 100;
        let buffer_ns = frames as u64 * 1_000_000_000 / u64::from(format.rate.max(1));
        let negotiated = Negotiated {
            rate: format.rate,
            channels: usize::from(format.channels),
            frames,
            latency_ns: stream_latency + buffer_ns,
            note,
        };
        Ok(Setup { client, event, format, negotiated })
    }
}

unsafe fn run(
    id: &str,
    wanted: &Wanted<'_>,
    ready: &SyncSender<Result<Negotiated, String>>,
    jobs: &Receiver<Job>,
    started: &SyncSender<Result<(), String>>,
    stop: &AtomicBool,
    fail: &Fail,
) {
    unsafe {
        let found = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|devices| devices.GetDevice(&HSTRING::from(id)))
            .map_err(|e| explain(&e));
        let setup = found.and_then(|device| set_up(&device, wanted));
        let setup = match setup {
            Ok(setup) => setup,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let _ = ready.send(Ok(setup.negotiated.clone()));
        // Nothing comes if the device was only being tried.
        if let Ok(job) = jobs.recv() {
            let mut task = 0;
            let priority = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task).ok();
            let result = match job {
                Job::Render(render) => play(&setup, render, started, stop),
                Job::Capture(capture) => record(&setup, capture, started, stop),
            };
            if let Err(e) = result {
                fail(e);
            }
            let _ = setup.client.Stop();
            if let Some(handle) = priority {
                let _ = AvRevertMmThreadCharacteristics(handle);
            }
        }
        let _ = CloseHandle(setup.event);
    }
}

/// Whether the device asked for the next buffer. `false` after a while
/// without, so that the caller can look whether to stop.
unsafe fn due(event: HANDLE) -> bool {
    unsafe { WaitForSingleObject(event, WAKE_MS) == WAIT_OBJECT_0 }
}

unsafe fn play(setup: &Setup, mut render: Render, started: &SyncSender<Result<(), String>>, stop: &AtomicBool) -> Result<(), String> {
    unsafe {
        let begin = || -> windows::core::Result<IAudioRenderClient> {
            let out: IAudioRenderClient = setup.client.GetService()?;
            // A silent buffer first, as exclusive mode plays the buffer that
            // is there when it starts.
            out.GetBuffer(setup.negotiated.frames as u32)?;
            out.ReleaseBuffer(setup.negotiated.frames as u32, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            setup.client.Start()?;
            Ok(out)
        };
        let out = match begin() {
            Ok(out) => {
                let _ = started.send(Ok(()));
                out
            }
            Err(e) => {
                let _ = started.send(Err(explain(&e)));
                return Ok(());
            }
        };
        let frames = setup.negotiated.frames;
        let channels = usize::from(setup.format.channels);
        let sample = setup.format.sample;
        let size = sample.bytes();
        let frame_bytes = setup.format.frame_bytes();
        let (mut left, mut right) = (vec![0.0_f32; frames], vec![0.0_f32; frames]);
        while !stop.load(Ordering::Acquire) {
            if !due(setup.event) {
                continue;
            }
            let data = out.GetBuffer(frames as u32).map_err(|e| explain(&e))?;
            // SAFETY: Windows hands out `frames` whole frames of this format.
            let bytes = std::slice::from_raw_parts_mut(data, frames * frame_bytes);
            render(&mut left, &mut right);
            for ((frame, &l), &r) in bytes.chunks_exact_mut(frame_bytes).zip(&left).zip(&right) {
                frame.fill(0);
                if channels == 1 {
                    sample.write(frame, (l + r) * 0.5);
                } else {
                    sample.write(frame, l);
                    sample.write(&mut frame[size..], r);
                }
            }
            out.ReleaseBuffer(frames as u32, 0).map_err(|e| explain(&e))?;
        }
        Ok(())
    }
}

unsafe fn record(setup: &Setup, mut capture: Capture, started: &SyncSender<Result<(), String>>, stop: &AtomicBool) -> Result<(), String> {
    unsafe {
        let begin = || -> windows::core::Result<IAudioCaptureClient> {
            let input: IAudioCaptureClient = setup.client.GetService()?;
            setup.client.Start()?;
            Ok(input)
        };
        let input = match begin() {
            Ok(input) => {
                let _ = started.send(Ok(()));
                input
            }
            Err(e) => {
                let _ = started.send(Err(explain(&e)));
                return Ok(());
            }
        };
        let channels = usize::from(setup.format.channels);
        let sample = setup.format.sample;
        let size = sample.bytes();
        let frame_bytes = setup.format.frame_bytes();
        let most = setup.negotiated.frames;
        let mut converted = vec![0.0_f32; most * channels];
        while !stop.load(Ordering::Acquire) {
            if !due(setup.event) {
                continue;
            }
            loop {
                let (mut data, mut count, mut flags) = (std::ptr::null_mut(), 0_u32, 0_u32);
                input.GetBuffer(&mut data, &mut count, &mut flags, None, None).map_err(|e| explain(&e))?;
                if count == 0 {
                    break;
                }
                let frames = (count as usize).min(most);
                let values = &mut converted[..frames * channels];
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    values.fill(0.0);
                } else {
                    // SAFETY: Windows hands out `count` whole frames of this format.
                    let bytes = std::slice::from_raw_parts(data, frames * frame_bytes);
                    for (value, at) in values.iter_mut().zip((0..).step_by(size)) {
                        *value = sample.read(&bytes[at..]);
                    }
                }
                capture(values);
                input.ReleaseBuffer(count).map_err(|e| explain(&e))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_survive_a_round_trip_in_every_format() {
        for sample in [Sample::F32, Sample::I16, Sample::I24, Sample::I32] {
            let step = match sample {
                Sample::I16 => 1.0 / 16_000.0,
                _ => 1.0e-6,
            };
            for value in [0.0, 0.5, -0.5, 0.999, -1.0, 0.123_456] {
                let mut bytes = [0_u8; 4];
                sample.write(&mut bytes, value);
                let back = sample.read(&bytes);
                assert!((back - value).abs() <= step, "{sample:?} {value} came back as {back}");
            }
        }
    }

    #[test]
    fn values_out_of_range_are_limited() {
        let mut bytes = [0_u8; 4];
        Sample::I16.write(&mut bytes, 4.0);
        assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), 32_767);
        Sample::I24.write(&mut bytes, -4.0);
        assert_eq!(Sample::I24.read(&bytes), -8_388_607.0 / 8_388_608.0);
        Sample::F32.write(&mut bytes, f32::NAN);
        assert_eq!(Sample::F32.read(&bytes), 0.0);
        Sample::I32.write(&mut bytes, 2.0);
        assert_eq!(i32::from_le_bytes(bytes), i32::MAX);
    }

    #[test]
    fn the_wave_format_describes_the_buffer() {
        let format = Format { rate: 48_000, channels: 2, sample: Sample::I32, valid_bits: 24 };
        let wave = format.wave(STEREO_MASK);
        let header = wave.Format;
        assert_eq!({ header.nBlockAlign }, 8);
        assert_eq!({ header.wBitsPerSample }, 32);
        assert_eq!({ header.nAvgBytesPerSec }, 384_000);
        assert_eq!({ header.cbSize }, 22);
        // SAFETY: a plain copy of a field that was set.
        assert_eq!(unsafe { wave.Samples.wValidBitsPerSample }, 24);
        assert_eq!({ wave.SubFormat }, SUBTYPE_PCM);
        let float = Format { sample: Sample::F32, valid_bits: 32, ..format }.wave(STEREO_MASK);
        assert_eq!({ float.SubFormat }, SUBTYPE_FLOAT);
    }

    #[test]
    fn formats_are_tried_in_order_without_repeats() {
        let list = candidates(&[48_000, 0, 48_000, 44_100], &[2, 2, 8]);
        assert_eq!(list.len(), 2 * 2 * 5);
        assert_eq!(list[0], Format { rate: 48_000, channels: 2, sample: Sample::F32, valid_bits: 32 });
        assert_eq!(list[5].channels, 8);
        assert_eq!(list[10].rate, 44_100);
    }

    #[test]
    fn buffer_lengths_become_periods() {
        assert_eq!(period_of(480, 48_000), 100_000, "10 ms");
        assert_eq!(period_of(128, 48_000), 26_667);
        assert_eq!(period_of(441, 44_100), 100_000);
    }
}
