//! FLAC and MP3 through Media Foundation, the media system that is part of
//! Windows. The editor loads its libraries only when they are first needed (see
//! ld-app's build script), because some editions of Windows come without them.

use crate::MediaError;
use crate::export::{ExportFormat, Layout};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSinkWriter, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_SINK_WRITER_DISABLE_THROTTLING, MF_SINK_WRITER_STATISTICS, MF_TRANSCODE_CONTAINERTYPE, MF_VERSION, MFAudioFormat_FLAC,
    MFAudioFormat_MP3, MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio, MFSTARTUP_LITE, MFShutdown, MFStartup,
    MFTranscodeContainerType_FLAC, MFTranscodeContainerType_MP3,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::{GUID, HSTRING, PCWSTR, w};

/// The longest that wait may be. It takes a few milliseconds as a rule, and
/// after this the last block is handed over whatever the encoder says.
const LONGEST_WAIT: Duration = Duration::from_secs(10);
const MISSING: &str = "Windows Media Foundation is not installed, so only WAV can be written. \
                       Windows N editions get it from the Media Feature Pack";
/// Samples handed over at a time.
const BLOCK_FRAMES: usize = 4096;
/// Media Foundation counts time in units of 100 nanoseconds.
const TICKS_PER_SECOND: u128 = 10_000_000;

pub(crate) fn encode(path: &Path, data: &[u8], layout: Layout, format: ExportFormat) -> Result<(), MediaError> {
    // On a thread of its own, so that how COM is set up here cannot clash with
    // how the caller uses it.
    let frame_bytes = usize::from(layout.channels) * usize::from(layout.bits / 8);
    std::thread::scope(|scope| {
        scope
            .spawn(|| on_this_thread(path, data.chunks(BLOCK_FRAMES * frame_bytes), layout, format, &|| ()))
            .join()
            .unwrap_or_else(|_| Err(MediaError::Write("the encoder failed".into())))
    })
}

fn installed(library: PCWSTR) -> bool {
    // SAFETY: the name is a constant, and the library stays loaded.
    unsafe { LoadLibraryW(library) }.is_ok()
}

fn on_this_thread<B: AsRef<[u8]>>(
    path: &Path,
    blocks: impl IntoIterator<Item = B>,
    layout: Layout,
    format: ExportFormat,
    ready: &dyn Fn(),
) -> Result<(), MediaError> {
    // Checked first: calling into a library that is not there ends the program.
    if !installed(w!("mfplat.dll")) || !installed(w!("mfreadwrite.dll")) {
        return Err(MediaError::Write(MISSING.into()));
    }
    let failed = |e: windows::core::Error| MediaError::Write(format!("the Windows {} encoder: {e}", format.label()));
    // SAFETY: the thread is new, so COM is not yet set up on it. Each setup
    // that succeeds is matched by its teardown after every object is gone.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(failed)?;
        let result = MFStartup(MF_VERSION, MFSTARTUP_LITE).and_then(|()| {
            let result = write(path, blocks, layout, format, ready);
            let _ = MFShutdown();
            result
        });
        CoUninitialize();
        result.map_err(failed)
    }
}

/// A description of uncompressed or compressed audio.
///
/// # Safety
/// Media Foundation must be running on this thread.
unsafe fn audio_type(subtype: &GUID, layout: Layout) -> windows::core::Result<IMFMediaType> {
    // SAFETY: the caller's.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(layout.channels))?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, layout.sample_rate)?;
        Ok(media)
    }
}

/// # Safety
/// Media Foundation must be running on this thread.
unsafe fn write<B: AsRef<[u8]>>(
    path: &Path,
    blocks: impl IntoIterator<Item = B>,
    layout: Layout,
    format: ExportFormat,
    ready: &dyn Fn(),
) -> windows::core::Result<()> {
    let frame_bytes = u32::from(layout.channels) * u32::from(layout.bits / 8);
    // SAFETY: the caller's. The one raw copy is bounded by the buffer's size.
    unsafe {
        let (container, encoded) = match format {
            ExportFormat::Mp3 { kbps } => {
                let encoded = audio_type(&MFAudioFormat_MP3, layout)?;
                encoded.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, kbps * 1000 / 8)?;
                (MFTranscodeContainerType_MP3, encoded)
            }
            _ => {
                let encoded = audio_type(&MFAudioFormat_FLAC, layout)?;
                encoded.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, u32::from(layout.bits))?;
                (MFTranscodeContainerType_FLAC, encoded)
            }
        };

        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 2)?;
        let attributes = attributes.ok_or_else(windows::core::Error::empty)?;
        // The temporary file's name does not say what is in it.
        attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &container)?;
        // Nothing is playing, so there is no reason to wait.
        attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer: IMFSinkWriter =
            MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)?;
        let stream = writer.AddStream(&encoded)?;

        let plain = audio_type(&MFAudioFormat_PCM, layout)?;
        plain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, u32::from(layout.bits))?;
        plain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, frame_bytes)?;
        plain.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, frame_bytes * layout.sample_rate)?;
        writer.SetInputMediaType(stream, &plain, None)?;
        writer.BeginWriting()?;
        ready();

        let ticks = |frames: usize| (frames as u128 * TICKS_PER_SECOND / u128::from(layout.sample_rate)) as i64;
        let mut frames_done = 0;
        let mut blocks = blocks.into_iter().peekable();
        while let Some(block) = blocks.next() {
            let block = block.as_ref();
            if blocks.peek().is_none() {
                wait_until_taken_in(&writer, stream)?;
            }
            let length = block.len() as u32;
            let buffer = MFCreateMemoryBuffer(length)?;
            let mut target = std::ptr::null_mut();
            buffer.Lock(&mut target, None, None)?;
            std::ptr::copy_nonoverlapping(block.as_ptr(), target, block.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(length)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            let frames = block.len() / frame_bytes as usize;
            sample.SetSampleTime(ticks(frames_done))?;
            sample.SetSampleDuration(ticks(frames_done + frames) - ticks(frames_done))?;
            writer.WriteSample(stream, &sample)?;
            frames_done += frames;
        }
        // Writes what is left and closes the file.
        writer.Finalize()
    }
}

/// Waits until the encoder has worked through all it was handed so far. Done
/// before the last block: when that one was handed over while others were
/// still waiting, the MP3 encoder now and then left the last three frames of
/// the sound out of the file. Waiting after it, before closing the file, does
/// not help.
///
/// # Safety
/// Media Foundation must be running on this thread.
unsafe fn wait_until_taken_in(writer: &IMFSinkWriter, stream: u32) -> windows::core::Result<()> {
    let began = Instant::now();
    loop {
        let mut now = MF_SINK_WRITER_STATISTICS { cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32, ..Default::default() };
        // SAFETY: `now` is of the size it says.
        unsafe { writer.GetStatistics(stream, &mut now)? };
        if (now.dwByteCountQueued == 0 && now.qwNumSamplesProcessed >= now.qwNumSamplesReceived) || began.elapsed() > LONGEST_WAIT {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// An encoder that is given the samples as they are made. It runs on a thread
/// of its own, which is also where COM is set up.
pub(crate) struct Stream {
    send: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    thread: Option<std::thread::JoinHandle<Result<(), MediaError>>>,
    /// Samples not yet sent: they go in blocks of [`BLOCK_FRAMES`], as when the
    /// whole is encoded at once.
    waiting: Vec<u8>,
    block_bytes: usize,
}

impl Stream {
    /// Starts the encoder, so that a missing one is known at once.
    pub(crate) fn start(path: &Path, layout: Layout, format: ExportFormat) -> Result<Self, MediaError> {
        let (send, receive) = std::sync::mpsc::sync_channel::<Vec<u8>>(64);
        let (up, started) = std::sync::mpsc::channel();
        let path = path.to_path_buf();
        let thread = std::thread::spawn(move || on_this_thread(&path, receive, layout, format, &|| {
            let _ = up.send(());
        }));
        let mut stream = Stream {
            send: Some(send),
            thread: Some(thread),
            waiting: Vec::new(),
            block_bytes: BLOCK_FRAMES * usize::from(layout.channels) * usize::from(layout.bits / 8),
        };
        if started.recv().is_err() {
            // It ended before it began.
            return Err(stream.end().err().unwrap_or_else(|| MediaError::Write("the encoder did not start".into())));
        }
        Ok(stream)
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), MediaError> {
        self.waiting.extend_from_slice(bytes);
        while self.waiting.len() >= self.block_bytes {
            let block: Vec<u8> = self.waiting.drain(..self.block_bytes).collect();
            self.send(block)?;
        }
        Ok(())
    }

    fn send(&mut self, block: Vec<u8>) -> Result<(), MediaError> {
        let sent = self.send.as_ref().is_some_and(|send| send.send(block).is_ok());
        if sent { Ok(()) } else { Err(self.end().err().unwrap_or_else(|| MediaError::Write("the encoder stopped".into()))) }
    }

    /// Closes the input and waits for the encoder.
    fn end(&mut self) -> Result<(), MediaError> {
        self.send = None;
        match self.thread.take() {
            Some(thread) => thread.join().unwrap_or_else(|_| Err(MediaError::Write("the encoder failed".into()))),
            None => Ok(()),
        }
    }

    /// Writes what is left and closes the file.
    pub(crate) fn finish(mut self) -> Result<(), MediaError> {
        let rest = std::mem::take(&mut self.waiting);
        if !rest.is_empty() {
            self.send(rest)?;
        }
        self.end()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The file is closed before the caller removes it.
        let _ = self.end();
    }
}
