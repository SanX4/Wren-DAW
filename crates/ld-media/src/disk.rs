//! Audio too long to hold in memory, kept as a working copy on disk: raw 32-bit
//! float frames at the engine's sample rate, in a temporary file that the
//! system deletes when Wren lets go of it.

use crate::Extent;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// Bytes read in one go, on the stack.
const READ_BYTES: usize = 4096;
/// Frames kept for drawing waveforms close up.
const RECENT_FRAMES: usize = 1 << 14;

/// A new file that is gone once it is closed, even if Wren is ended abruptly.
fn temporary_file() -> io::Result<(File, PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = std::env::temp_dir();
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("wren-audio-{}-{number}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
            const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
            options.attributes(FILE_ATTRIBUTE_TEMPORARY).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
        }
        match options.open(&path) {
            Ok(file) => {
                #[cfg(not(windows))]
                std::fs::remove_file(&path)?;
                return Ok((file, path));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Fills `buffer` from `offset` bytes into the file.
fn read_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buffer.is_empty() {
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, buffer, offset);
        #[cfg(not(windows))]
        let read = std::os::unix::fs::FileExt::read_at(file, buffer, offset);
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buffer = &mut buffer[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Writes a working copy, a piece at a time.
pub struct DiskWriter {
    out: BufWriter<File>,
    channels: usize,
    sample_rate: u32,
    frames: usize,
}

impl DiskWriter {
    /// `channels` is one or two.
    pub fn new(channels: usize, sample_rate: u32) -> io::Result<Self> {
        Ok(Self {
            out: BufWriter::with_capacity(1 << 20, temporary_file()?.0),
            channels: channels.clamp(1, 2),
            sample_rate: sample_rate.max(1),
            frames: 0,
        })
    }

    /// Appends frames given as one slice per channel, all of one length.
    pub fn push(&mut self, channels: &[Vec<f32>]) -> io::Result<()> {
        debug_assert_eq!(channels.len(), self.channels);
        let frames = channels[0].len();
        for i in 0..frames {
            for channel in channels {
                self.out.write_all(&channel[i].to_le_bytes())?;
            }
        }
        self.frames += frames;
        Ok(())
    }

    pub fn finish(self) -> io::Result<DiskAudio> {
        let file = self.out.into_inner().map_err(io::IntoInnerError::into_error)?;
        Ok(DiskAudio {
            file,
            channels: self.channels,
            sample_rate: self.sample_rate,
            frames: self.frames,
            recent: Mutex::default(),
        })
    }
}

/// The last stretch read for drawing.
#[derive(Default)]
struct Recent {
    start: usize,
    left: Vec<f32>,
    right: Vec<f32>,
}

/// A finished working copy. It can be read from several threads at once.
pub struct DiskAudio {
    file: File,
    channels: usize,
    sample_rate: u32,
    frames: usize,
    recent: Mutex<Recent>,
}

impl DiskAudio {
    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn channel_count(&self) -> usize {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Reads the frames from `start` into `left` and `right`, which are the
    /// same length. Mono audio goes to both; past the end is silence. Does not
    /// allocate, but does wait for the disk: never call it while playing live.
    pub fn read(&self, start: usize, left: &mut [f32], right: &mut [f32]) -> io::Result<()> {
        debug_assert_eq!(left.len(), right.len());
        let frame_bytes = self.channels * 4;
        let available = self.frames.saturating_sub(start).min(left.len());
        left[available..].fill(0.0);
        right[available..].fill(0.0);
        let mut buffer = [0_u8; READ_BYTES];
        let per_read = READ_BYTES / frame_bytes;
        let mut done = 0;
        while done < available {
            let count = (available - done).min(per_read);
            let bytes = &mut buffer[..count * frame_bytes];
            read_at(&self.file, bytes, ((start + done) * frame_bytes) as u64)?;
            for (i, frame) in bytes.chunks_exact(frame_bytes).enumerate() {
                let sample = |at: usize| f32::from_le_bytes([frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]);
                left[done + i] = sample(0);
                right[done + i] = sample(frame_bytes - 4);
            }
            done += count;
        }
        Ok(())
    }
}

impl Extent for DiskAudio {
    fn frames(&self) -> usize {
        self.frames
    }

    /// For drawing, on the UI thread. A stretch that cannot be read is flat.
    fn extent(&self, channel: usize, start: usize, end: usize) -> (f32, f32) {
        let end = end.min(self.frames);
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut low, mut high) = (0.0_f32, 0.0_f32);
        let mut at = start;
        while at < end {
            if !(recent.start..recent.start + recent.left.len()).contains(&at) {
                // Aligned, so that neighbouring pixels share one read.
                let first = at - at % RECENT_FRAMES;
                let count = RECENT_FRAMES.min(self.frames - first);
                let recent = &mut *recent;
                recent.start = first;
                recent.left.resize(count, 0.0);
                recent.right.resize(count, 0.0);
                if self.read(first, &mut recent.left, &mut recent.right).is_err() {
                    recent.left.clear();
                    return (low, high);
                }
            }
            let samples = if channel == 0 { &recent.left } else { &recent.right };
            let from = at - recent.start;
            let to = (end - recent.start).min(samples.len());
            for &s in &samples[from..to] {
                low = low.min(s);
                high = high.max(s);
            }
            at = recent.start + to;
        }
        (low, high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(channels: &[Vec<f32>]) -> DiskAudio {
        let mut writer = DiskWriter::new(channels.len(), 48_000).unwrap();
        // In uneven pieces.
        let mut start = 0;
        for size in [1, 700, 5_000, 3].iter().cycle() {
            let end = (start + size).min(channels[0].len());
            writer.push(&channels.iter().map(|c| c[start..end].to_vec()).collect::<Vec<_>>()).unwrap();
            start = end;
            if start == channels[0].len() {
                break;
            }
        }
        writer.finish().unwrap()
    }

    fn rising(len: usize, scale: f32) -> Vec<f32> {
        (0..len).map(|i| i as f32 / len as f32 * scale).collect()
    }

    #[test]
    fn what_was_written_is_read_back_from_anywhere() {
        let stereo = [rising(40_000, 0.5), rising(40_000, -0.9)];
        let disk = written(&stereo);
        assert_eq!((disk.frames(), disk.channel_count(), disk.sample_rate()), (40_000, 2, 48_000));
        let (mut left, mut right) = (vec![9.0; 3_000], vec![9.0; 3_000]);
        for start in [0, 1, 16_383, 37_000] {
            disk.read(start, &mut left, &mut right).unwrap();
            assert_eq!(left, stereo[0][start..start + 3_000]);
            assert_eq!(right, stereo[1][start..start + 3_000]);
        }
        // Past the end is silence.
        disk.read(39_000, &mut left, &mut right).unwrap();
        assert_eq!(left[..1_000], stereo[0][39_000..]);
        assert!(left[1_000..].iter().chain(&right[1_000..]).all(|&s| s == 0.0));
        disk.read(50_000, &mut left, &mut right).unwrap();
        assert!(left.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn mono_is_read_to_both_sides() {
        let mono = [rising(5_000, 0.7)];
        let disk = written(&mono);
        let (mut left, mut right) = (vec![0.0; 100], vec![0.0; 100]);
        disk.read(2_000, &mut left, &mut right).unwrap();
        assert_eq!(left, mono[0][2_000..2_100]);
        assert_eq!(left, right);
    }

    #[test]
    fn extents_cross_what_was_last_read() {
        let mut samples = vec![0.1; 50_000];
        samples[RECENT_FRAMES - 1] = -0.5;
        samples[RECENT_FRAMES * 2 + 5] = 0.75;
        let disk = written(&[samples]);
        assert_eq!(disk.extent(0, 0, 50_000), (-0.5, 0.75));
        assert_eq!(disk.extent(0, 100, 200), (0.0, 0.1));
        assert_eq!(disk.extent(0, RECENT_FRAMES - 2, RECENT_FRAMES), (-0.5, 0.1));
        assert_eq!(disk.extent(0, 60_000, 70_000), (0.0, 0.0));
    }

    #[test]
    fn a_working_copy_leaves_nothing_behind() {
        let (mut file, path) = temporary_file().unwrap();
        file.write_all(b"audio").unwrap();
        drop(file);
        assert!(!path.exists());
    }
}
