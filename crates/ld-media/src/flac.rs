//! FLAC written here, not by Windows. Frames do not depend on each other, so
//! they are encoded all at once on every thread the computer has, and the file
//! is the frames in order.
//!
//! The samples come back out of the file exactly as they went in. Only the size
//! of the file depends on how well each frame is predicted.

use crate::MediaError;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Samples in a frame, but for the last.
const BLOCK: usize = 4096;
/// Highest order of linear prediction.
const MAX_ORDER: usize = 12;
/// Bits of each quantized prediction coefficient.
const PRECISION: u32 = 12;
/// Highest partition order of the residual, which sets how often its Rice
/// parameter can change: 64 times in a frame.
const MAX_PARTITION_ORDER: u32 = 6;
/// Frames shorter than this are not predicted.
const SHORTEST_PREDICTED: usize = 32;

// ---- bits and checksums -----------------------------------------------------

/// Bits put one after another, the first at the top of a byte.
struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn new() -> Self {
        Bits { out: Vec::with_capacity(BLOCK * 4), held: 0, count: 0 }
    }

    /// The low `n` bits of `value`, `n` at most 32.
    fn put(&mut self, value: u64, n: u32) {
        debug_assert!(n <= 32);
        self.held = (self.held << n) | (value & ((1_u64 << n) - 1));
        self.count += n;
        while self.count >= 8 {
            self.out.push((self.held >> (self.count - 8)) as u8);
            self.count -= 8;
        }
        self.held &= (1_u64 << self.count) - 1;
    }

    fn put_signed(&mut self, value: i32, n: u32) {
        self.put(u64::from(value as u32), n);
    }

    /// `zeros` zero bits, then a one.
    fn unary(&mut self, mut zeros: u32) {
        while zeros >= 32 {
            self.put(0, 32);
            zeros -= 32;
        }
        self.put(1, zeros + 1);
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0_u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

const fn crc16_table() -> [u16; 256] {
    let mut table = [0_u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC16: [u16; 256] = crc16_table();

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0_u16, |crc, &b| (crc << 8) ^ CRC16[usize::from((crc >> 8) as u8 ^ b)])
}

/// MD5, which FLAC keeps of the samples so that a player can check them.
struct Md5 {
    state: [u32; 4],
    pending: Vec<u8>,
    length: u64,
}

const MD5_SHIFTS: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16,
    23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

impl Md5 {
    fn new() -> Self {
        Md5 { state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476], pending: Vec::with_capacity(64), length: 0 }
    }

    fn block(&mut self, chunk: &[u8]) {
        static CONSTANTS: std::sync::OnceLock<[u32; 64]> = std::sync::OnceLock::new();
        let constants = CONSTANTS.get_or_init(|| std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32));
        let mut words = [0_u32; 16];
        for (word, bytes) in words.iter_mut().zip(chunk.chunks_exact(4)) {
            *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (mix, index) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a.wrapping_add(mix).wrapping_add(constants[i]).wrapping_add(words[index]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(sum.rotate_left(MD5_SHIFTS[i]));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.length += data.len() as u64;
        if !self.pending.is_empty() {
            let take = (64 - self.pending.len()).min(data.len());
            self.pending.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.pending.len() == 64 {
                let full = std::mem::take(&mut self.pending);
                self.block(&full);
            }
        }
        let whole = data.len() / 64 * 64;
        for chunk in data[..whole].chunks_exact(64) {
            self.block(chunk);
        }
        self.pending.extend_from_slice(&data[whole..]);
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.length.wrapping_mul(8);
        let mut tail = vec![0x80_u8];
        while (self.pending.len() + tail.len()) % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_le_bytes());
        let pending = std::mem::take(&mut self.pending);
        let mut rest = pending;
        rest.extend_from_slice(&tail);
        for chunk in rest.chunks_exact(64) {
            self.block(chunk);
        }
        let mut digest = [0_u8; 16];
        for (bytes, word) in digest.chunks_exact_mut(4).zip(self.state) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        digest
    }
}

// ---- predicting one channel of a frame ---------------------------------------

/// How the samples of a subframe are rebuilt.
enum Kind {
    Constant(i32),
    Verbatim,
    Fixed(usize),
    Lpc { shift: u32, coefficients: Vec<i32> },
}

/// How a residual is cut into runs that each have a Rice parameter.
struct Rice {
    /// 0 for parameters of four bits, 1 for five.
    method: u32,
    order: u32,
    parameters: Vec<u32>,
}

/// A way to write one channel of a frame, and what it costs in bits.
struct Plan {
    kind: Kind,
    bits: u64,
    /// The residual, in zigzag form.
    residual: Vec<u32>,
    rice: Option<Rice>,
}

fn zigzag(value: i64) -> Option<u32> {
    if value < i64::from(i32::MIN) || value > i64::from(i32::MAX) {
        return None;
    }
    let value = value as i32;
    Some(((value << 1) ^ (value >> 31)) as u32)
}

fn fixed_residual(samples: &[i32], order: usize) -> Option<Vec<u32>> {
    let s = |i: usize| i64::from(samples[i]);
    (order..samples.len())
        .map(|i| {
            let predicted = match order {
                0 => 0,
                1 => s(i - 1),
                2 => 2 * s(i - 1) - s(i - 2),
                3 => 3 * s(i - 1) - 3 * s(i - 2) + s(i - 3),
                _ => 4 * s(i - 1) - 6 * s(i - 2) + 4 * s(i - 3) - s(i - 4),
            };
            zigzag(s(i) - predicted)
        })
        .collect()
}

fn lpc_residual(samples: &[i32], coefficients: &[i32], shift: u32) -> Option<Vec<u32>> {
    let order = coefficients.len();
    (order..samples.len())
        .map(|i| {
            let mut sum = 0_i64;
            for (j, &c) in coefficients.iter().enumerate() {
                sum += i64::from(c) * i64::from(samples[i - 1 - j]);
            }
            zigzag(i64::from(samples[i]) - (sum >> shift))
        })
        .collect()
}

/// Cuts the residual into runs and picks each run's Rice parameter. Gives the
/// bits it takes, without the header of the subframe.
fn rice_plan(residual: &[u32], block: usize, warmup: usize) -> (u64, Rice) {
    // Part lengths must divide the block and leave the first part room for the
    // warm-up samples.
    let mut deepest = 0;
    while deepest < MAX_PARTITION_ORDER
        && block % (2_usize << deepest) == 0
        && (block >> (deepest + 1)) > warmup
    {
        deepest += 1;
    }
    let parts = 1_usize << deepest;
    let length = block >> deepest;
    // Sum and count of each finest part.
    let mut sums = vec![(0_u64, 0_u64); parts];
    for (p, slot) in sums.iter_mut().enumerate() {
        let first = (p * length).saturating_sub(warmup);
        let last = ((p + 1) * length).saturating_sub(warmup);
        slot.0 = residual[first..last].iter().map(|&u| u64::from(u)).sum();
        slot.1 = (last - first) as u64;
    }
    let mut best: Option<(u64, Rice)> = None;
    let mut order = deepest;
    loop {
        let mut total = 0_u64;
        let mut parameters = Vec::with_capacity(sums.len());
        for &(sum, count) in &sums {
            let guess = if count == 0 || sum == 0 { 0 } else { (63 - (sum / count).max(1).leading_zeros()).min(30) };
            let (mut k_best, mut bits_best) = (0, u64::MAX);
            for k in guess.saturating_sub(1)..=(guess + 1).min(30) {
                let bits = count * u64::from(k + 1) + (sum >> k);
                if bits < bits_best {
                    (k_best, bits_best) = (k, bits);
                }
            }
            parameters.push(k_best);
            total += bits_best;
        }
        let method = u32::from(parameters.iter().any(|&k| k > 14));
        total += sums.len() as u64 * u64::from(4 + method) + 6;
        if best.as_ref().is_none_or(|b| total < b.0) {
            best = Some((total, Rice { method, order, parameters }));
        }
        if order == 0 {
            break;
        }
        order -= 1;
        sums = sums.chunks(2).map(|pair| (pair[0].0 + pair[1].0, pair[0].1 + pair[1].1)).collect();
    }
    best.unwrap_or((0, Rice { method: 0, order: 0, parameters: vec![0] }))
}

/// Linear prediction coefficients by order, found with the samples windowed.
fn predictors(samples: &[i32], most: usize) -> Vec<(f64, Vec<f64>)> {
    let n = samples.len();
    let taper = n / 4;
    let windowed: Vec<f64> = samples
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let edge = i.min(n - 1 - i);
            let weight = if edge < taper { 0.5 - 0.5 * (std::f64::consts::PI * edge as f64 / taper as f64).cos() } else { 1.0 };
            f64::from(s) * weight
        })
        .collect();
    let mut autocorrelation = vec![0.0_f64; most + 1];
    for (lag, slot) in autocorrelation.iter_mut().enumerate() {
        *slot = windowed[lag..].iter().zip(&windowed).map(|(a, b)| a * b).sum();
    }
    if autocorrelation[0] <= 0.0 {
        return Vec::new();
    }
    autocorrelation[0] *= 1.0 + 1.0e-9;
    // Levinson-Durbin: the coefficients and the remaining error at each order.
    let mut found: Vec<(f64, Vec<f64>)> = Vec::with_capacity(most);
    let mut current: Vec<f64> = Vec::new();
    let mut error = autocorrelation[0];
    for order in 1..=most {
        let mut reflection = autocorrelation[order];
        for (j, c) in current.iter().enumerate() {
            reflection -= c * autocorrelation[order - 1 - j];
        }
        reflection /= error;
        let mut next = vec![0.0; order];
        for j in 0..order - 1 {
            next[j] = current[j] - reflection * current[order - 2 - j];
        }
        next[order - 1] = reflection;
        error *= 1.0 - reflection * reflection;
        current = next;
        if error <= 0.0 {
            break;
        }
        found.push((error, current.clone()));
    }
    found
}

/// The coefficients as integers, and the right shift that undoes them.
fn quantize(coefficients: &[f64]) -> Option<(Vec<i32>, u32)> {
    let largest = coefficients.iter().fold(0.0_f64, |m, c| m.max(c.abs()));
    if largest <= 0.0 || !largest.is_finite() {
        return None;
    }
    let exponent = largest.log2().floor() as i32 + 1;
    let shift = (PRECISION as i32 - exponent - 1).clamp(0, 15) as u32;
    let (low, high) = (-(1_i64 << (PRECISION - 1)), (1_i64 << (PRECISION - 1)) - 1);
    let scale = f64::from(1_u32 << shift);
    let mut carried = 0.0;
    let integers = coefficients
        .iter()
        .map(|c| {
            let wanted = c * scale + carried;
            let q = (wanted.round() as i64).clamp(low, high);
            carried = wanted - q as f64;
            q as i32
        })
        .collect();
    Some((integers, shift))
}

/// The cheapest way found to write `samples`, which are `bps` bits wide.
fn plan(samples: &[i32], bps: u32) -> Plan {
    let n = samples.len();
    if samples.iter().all(|&s| s == samples[0]) {
        return Plan { kind: Kind::Constant(samples[0]), bits: 8 + u64::from(bps), residual: Vec::new(), rice: None };
    }
    let mut best = Plan { kind: Kind::Verbatim, bits: 8 + n as u64 * u64::from(bps), residual: Vec::new(), rice: None };
    if n < SHORTEST_PREDICTED {
        return best;
    }
    // The fixed predictor with the smallest residual.
    let mut fixed: Option<(u64, usize, Vec<u32>)> = None;
    for order in 0..=4_usize {
        let Some(residual) = fixed_residual(samples, order) else { continue };
        let size: u64 = residual.iter().map(|&u| u64::from(u)).sum();
        if fixed.as_ref().is_none_or(|f| size < f.0) {
            fixed = Some((size, order, residual));
        }
    }
    if let Some((_, order, residual)) = fixed {
        let (rice_bits, rice) = rice_plan(&residual, n, order);
        let bits = 8 + order as u64 * u64::from(bps) + rice_bits;
        if bits < best.bits {
            best = Plan { kind: Kind::Fixed(order), bits, residual, rice: Some(rice) };
        }
    }
    // Linear prediction at the order that looks best, and at half of it.
    let found = predictors(samples, MAX_ORDER);
    let estimate = |order: usize| {
        let remaining = (n - order) as f64;
        0.5 * (found[order - 1].0 / remaining).max(1.0e-9).log2() * remaining + (order as u32 * (PRECISION + bps)) as f64
    };
    let Some(top) = (1..=found.len()).min_by(|&a, &b| estimate(a).total_cmp(&estimate(b))) else { return best };
    for order in [top, (top / 2).max(1)].into_iter().take(if top > 1 { 2 } else { 1 }) {
        let Some((coefficients, shift)) = quantize(&found[order - 1].1) else { continue };
        let Some(residual) = lpc_residual(samples, &coefficients, shift) else { continue };
        let (rice_bits, rice) = rice_plan(&residual, n, order);
        let bits = 8 + order as u64 * u64::from(bps) + 4 + 5 + order as u64 * u64::from(PRECISION) + rice_bits;
        if bits < best.bits {
            best = Plan { kind: Kind::Lpc { shift, coefficients }, bits, residual, rice: Some(rice) };
        }
    }
    best
}

fn write_subframe(out: &mut Bits, samples: &[i32], bps: u32, plan: &Plan) {
    let warmup = |out: &mut Bits, count: usize| {
        for &s in &samples[..count] {
            out.put_signed(s, bps);
        }
    };
    match &plan.kind {
        Kind::Constant(value) => {
            out.put(0, 8);
            out.put_signed(*value, bps);
        }
        Kind::Verbatim => {
            out.put(0b0000_0010, 8);
            warmup(out, samples.len());
        }
        Kind::Fixed(order) => {
            out.put(0b0001_0000 | ((*order as u64) << 1), 8);
            warmup(out, *order);
        }
        Kind::Lpc { shift, coefficients } => {
            let order = coefficients.len();
            out.put(0b0100_0000 | (((order - 1) as u64) << 1), 8);
            warmup(out, order);
            out.put(u64::from(PRECISION - 1), 4);
            out.put(u64::from(*shift), 5);
            for &c in coefficients {
                out.put_signed(c, PRECISION);
            }
        }
    }
    let Some(rice) = &plan.rice else { return };
    out.put(u64::from(rice.method), 2);
    out.put(u64::from(rice.order), 4);
    let parameter_bits = 4 + rice.method;
    let escape = (1_u32 << parameter_bits) - 1;
    debug_assert!(rice.parameters.iter().all(|&k| k < escape));
    let warm = samples.len() - plan.residual.len();
    let length = samples.len() >> rice.order;
    let mut from = 0;
    for (p, &k) in rice.parameters.iter().enumerate() {
        out.put(u64::from(k), parameter_bits);
        let count = if p == 0 { length - warm } else { length };
        for &u in &plan.residual[from..from + count] {
            out.unary(u >> k);
            out.put(u64::from(u), k);
        }
        from += count;
    }
}

// ---- frames and the file -----------------------------------------------------

fn utf8_number(number: u64, out: &mut Vec<u8>) {
    if number < 0x80 {
        out.push(number as u8);
        return;
    }
    let length = match number {
        0..0x800 => 2,
        0x800..0x1_0000 => 3,
        0x1_0000..0x20_0000 => 4,
        0x20_0000..0x400_0000 => 5,
        _ => 6,
    };
    out.push((0xFF00_u32 >> length) as u8 | (number >> (6 * (length - 1))) as u8);
    for i in (0..length - 1).rev() {
        out.push(0x80 | ((number >> (6 * i)) & 0x3F) as u8);
    }
}

fn rate_code(rate: u32) -> u8 {
    match rate {
        88_200 => 1,
        176_400 => 2,
        192_000 => 3,
        8_000 => 4,
        16_000 => 5,
        22_050 => 6,
        24_000 => 7,
        32_000 => 8,
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        // Left to the stream's header.
        _ => 0,
    }
}

/// One frame: the samples `first..first + length` of every channel.
fn frame(number: u64, channels: &[&[i32]], rate: u32, bps: u32) -> Vec<u8> {
    let length = channels[0].len();
    let mut header = vec![0xFF, 0xF8];
    let size_code: u8 = if length == BLOCK { 12 } else { 7 };
    let size_bits = match bps {
        8 => 1,
        12 => 2,
        16 => 4,
        20 => 5,
        24 => 6,
        32 => 7,
        _ => 0,
    };
    // The channel arrangement is settled below; this byte is filled in then.
    header.push((size_code << 4) | rate_code(rate));
    header.push(0);
    utf8_number(number, &mut header);
    if size_code == 7 {
        header.extend_from_slice(&((length - 1) as u16).to_be_bytes());
    }

    let mut body = Bits::new();
    let assignment;
    if let [left, right] = channels {
        let side: Vec<i32> = left.iter().zip(*right).map(|(l, r)| l - r).collect();
        let mid: Vec<i32> = left.iter().zip(*right).map(|(l, r)| ((i64::from(*l) + i64::from(*r)) >> 1) as i32).collect();
        let (pl, pr, ps, pm) = (plan(left, bps), plan(right, bps), plan(&side, bps + 1), plan(&mid, bps));
        // Independent, left and side, side and right, mid and side.
        let totals = [pl.bits + pr.bits, pl.bits + ps.bits, ps.bits + pr.bits, pm.bits + ps.bits];
        let choice = (0..4).min_by_key(|&i| totals[i]).unwrap_or(0);
        match choice {
            0 => {
                assignment = 1;
                write_subframe(&mut body, left, bps, &pl);
                write_subframe(&mut body, right, bps, &pr);
            }
            1 => {
                assignment = 8;
                write_subframe(&mut body, left, bps, &pl);
                write_subframe(&mut body, &side, bps + 1, &ps);
            }
            2 => {
                assignment = 9;
                write_subframe(&mut body, &side, bps + 1, &ps);
                write_subframe(&mut body, right, bps, &pr);
            }
            _ => {
                assignment = 10;
                write_subframe(&mut body, &mid, bps, &pm);
                write_subframe(&mut body, &side, bps + 1, &ps);
            }
        }
    } else {
        assignment = (channels.len() - 1) as u8;
        for channel in channels {
            write_subframe(&mut body, channel, bps, &plan(channel, bps));
        }
    }
    body.align();
    header[3] = (assignment << 4) | (size_bits << 1);
    header.push(crc8(&header));
    let mut out = header;
    out.extend_from_slice(&body.out);
    let crc = crc16(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

/// Writes `channels` (one to eight, all as long as each other) as a FLAC file
/// of `bits` bits, 16 or 24. Subframes of the other sizes are not made here.
pub(crate) fn write(path: &Path, channels: &[Vec<i32>], rate: u32, bits: u16) -> Result<(), MediaError> {
    let frames = channels.first().map_or(0, Vec::len);
    let bps = u32::from(bits);
    let blocks = frames.div_ceil(BLOCK);
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(blocks).max(1);

    let (digest, mut encoded) = std::thread::scope(|scope| {
        let digest = scope.spawn(|| {
            let mut md5 = Md5::new();
            let width = usize::from(bits / 8);
            let mut bytes = Vec::with_capacity(BLOCK * 16 * width);
            for first in (0..frames).step_by(BLOCK * 16) {
                bytes.clear();
                for frame in first..(first + BLOCK * 16).min(frames) {
                    for channel in channels {
                        bytes.extend_from_slice(&channel[frame].to_le_bytes()[..width]);
                    }
                }
                md5.update(&bytes);
            }
            md5.finish()
        });
        let jobs: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine: Vec<(usize, Vec<u8>)> = Vec::new();
                    loop {
                        let block = next.fetch_add(1, Ordering::Relaxed);
                        if block >= blocks {
                            return mine;
                        }
                        let range = block * BLOCK..((block + 1) * BLOCK).min(frames);
                        let parts: Vec<&[i32]> = channels.iter().map(|c| &c[range.clone()]).collect();
                        mine.push((block, frame(block as u64, &parts, rate, bps)));
                    }
                })
            })
            .collect();
        let mut all: Vec<(usize, Vec<u8>)> = Vec::with_capacity(blocks);
        for job in jobs {
            match job.join() {
                Ok(done) => all.extend(done),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        (digest.join().unwrap_or([0; 16]), all)
    });
    encoded.sort_by_key(|(block, _)| *block);

    let sizes = encoded.iter().map(|(_, bytes)| bytes.len());
    let (smallest, largest) = (sizes.clone().min().unwrap_or(0), sizes.max().unwrap_or(0));
    let info = stream_info(frames, smallest, largest, rate, channels.len(), bits, digest);

    let mut file = std::io::BufWriter::with_capacity(4 << 20, std::fs::File::create(path)?);
    file.write_all(b"fLaC")?;
    file.write_all(&[0x80, 0, 0, 34])?;
    file.write_all(&info)?;
    for (_, bytes) in &encoded {
        file.write_all(bytes)?;
    }
    file.flush()?;
    Ok(())
}

/// The STREAMINFO block's 34 bytes.
fn stream_info(frames: usize, smallest: usize, largest: usize, rate: u32, channels: usize, bits: u16, digest: [u8; 16]) -> Vec<u8> {
    // A header may not say less than 16, whatever the last frame holds.
    let block_size = frames.min(BLOCK).max(16);
    let mut info = Bits::new();
    info.put(block_size as u64, 16);
    info.put(block_size as u64, 16);
    info.put(smallest as u64, 24);
    info.put(largest as u64, 24);
    info.put(u64::from(rate), 20);
    info.put((channels - 1) as u64, 3);
    info.put(u64::from(bits - 1), 5);
    info.put((frames >> 32) as u64, 4);
    info.put((frames & 0xFFFF_FFFF) as u64, 32);
    for byte in digest {
        info.put(u64::from(byte), 8);
    }
    info.out
}

/// Blocks encoded at a time by a [`Stream`]: about six seconds at 44.1 kHz.
const BATCH_BLOCKS: usize = 64;

/// A FLAC file written as the samples arrive. The frames are the same as
/// [`write`] makes of the same samples, however they are handed over.
pub(crate) struct Stream {
    file: std::io::BufWriter<std::fs::File>,
    md5: Md5,
    rate: u32,
    bits: u16,
    /// Samples not yet in a frame, one `Vec` per channel.
    waiting: Vec<Vec<i32>>,
    blocks: u64,
    frames: usize,
    smallest: usize,
    largest: usize,
}

impl Stream {
    /// `channels` is one to eight.
    pub(crate) fn create(path: &Path, channels: usize, rate: u32, bits: u16) -> Result<Self, MediaError> {
        let mut file = std::io::BufWriter::with_capacity(4 << 20, std::fs::File::create(path)?);
        // The real STREAMINFO is written at the end, when its figures are known.
        file.write_all(b"fLaC")?;
        file.write_all(&[0x80, 0, 0, 34])?;
        file.write_all(&[0; 34])?;
        Ok(Self {
            file,
            md5: Md5::new(),
            rate,
            bits,
            waiting: vec![Vec::new(); channels],
            blocks: 0,
            frames: 0,
            smallest: usize::MAX,
            largest: 0,
        })
    }

    pub(crate) fn push(&mut self, channels: &[Vec<i32>]) -> Result<(), MediaError> {
        for (waiting, more) in self.waiting.iter_mut().zip(channels) {
            waiting.extend_from_slice(more);
        }
        while self.waiting[0].len() >= BATCH_BLOCKS * BLOCK {
            self.encode(BATCH_BLOCKS * BLOCK)?;
        }
        Ok(())
    }

    /// Writes the first `frames` waiting samples as frames.
    fn encode(&mut self, frames: usize) -> Result<(), MediaError> {
        let width = usize::from(self.bits / 8);
        let bps = u32::from(self.bits);
        let blocks = frames.div_ceil(BLOCK);
        let first = self.blocks;
        let rate = self.rate;
        let now: Vec<&[i32]> = self.waiting.iter().map(|c| &c[..frames]).collect();
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(blocks).max(1);
        let md5 = &mut self.md5;
        let mut encoded: Vec<(usize, Vec<u8>)> = std::thread::scope(|scope| {
            let sum = scope.spawn(|| {
                let mut bytes = Vec::with_capacity(BLOCK * 16 * width);
                for start in (0..frames).step_by(BLOCK * 16) {
                    bytes.clear();
                    for frame in start..(start + BLOCK * 16).min(frames) {
                        for channel in &now {
                            bytes.extend_from_slice(&channel[frame].to_le_bytes()[..width]);
                        }
                    }
                    md5.update(&bytes);
                }
            });
            let jobs: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let block = next.fetch_add(1, Ordering::Relaxed);
                            if block >= blocks {
                                return mine;
                            }
                            let range = block * BLOCK..((block + 1) * BLOCK).min(frames);
                            let parts: Vec<&[i32]> = now.iter().map(|c| &c[range.clone()]).collect();
                            mine.push((block, frame(first + block as u64, &parts, rate, bps)));
                        }
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(blocks);
            for job in jobs {
                match job.join() {
                    Ok(done) => all.extend(done),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            if let Err(panic) = sum.join() {
                std::panic::resume_unwind(panic);
            }
            all
        });
        encoded.sort_by_key(|(block, _)| *block);
        for (_, bytes) in &encoded {
            self.smallest = self.smallest.min(bytes.len());
            self.largest = self.largest.max(bytes.len());
            self.file.write_all(bytes)?;
        }
        self.blocks += blocks as u64;
        self.frames += frames;
        for channel in &mut self.waiting {
            channel.drain(..frames);
        }
        Ok(())
    }

    /// Writes the last frame and the file's header.
    pub(crate) fn finish(mut self) -> Result<(), MediaError> {
        use std::io::{Seek, SeekFrom};
        let rest = self.waiting[0].len();
        if rest > 0 {
            self.encode(rest)?;
        }
        let smallest = if self.smallest == usize::MAX { 0 } else { self.smallest };
        let info = stream_info(self.frames, smallest, self.largest, self.rate, self.waiting.len(), self.bits, self.md5.finish());
        self.file.seek(SeekFrom::Start(8))?;
        self.file.write_all(&info)?;
        self.file.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(digest: [u8; 16]) -> String {
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn md5_matches_the_published_answers() {
        let md5 = |text: &[u8], cut: usize| {
            let mut m = Md5::new();
            for piece in text.chunks(cut) {
                m.update(piece);
            }
            hex(m.finish())
        };
        assert_eq!(md5(b"", 1), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5(b"abc", 1), "900150983cd24fb0d6963f7d28e17f72");
        let long = "1234567890".repeat(8);
        assert_eq!(md5(long.as_bytes(), 80), "57edf4a22be3c955ac49da2e2107b67a");
        assert_eq!(md5(long.as_bytes(), 7), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn crcs_match_the_published_answers() {
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(crc16(b"123456789"), 0xFEE8);
    }

    #[test]
    fn frame_numbers_are_written_as_utf8() {
        let mut out = Vec::new();
        for number in [0_u64, 127, 128, 2047, 2048, 65_535, 65_536] {
            utf8_number(number, &mut out);
        }
        let mut expected = Vec::new();
        for number in [0_u32, 127, 128, 2047, 2048, 65_535, 65_536] {
            let mut buffer = [0_u8; 4];
            expected.extend_from_slice(char::from_u32(number).unwrap().encode_utf8(&mut buffer).as_bytes());
        }
        assert_eq!(out, expected);
    }

    #[test]
    fn bits_are_packed_from_the_top_of_each_byte() {
        let mut bits = Bits::new();
        bits.put(0b101, 3);
        bits.unary(2);
        bits.put_signed(-1, 5);
        bits.align();
        assert_eq!(bits.out, vec![0b1010_0111, 0b1110_0000]);
    }
}
