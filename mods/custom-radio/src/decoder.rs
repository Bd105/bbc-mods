//! Built-in pure-Rust audio decoder (`symphonia` + `rubato`) -> 48 kHz stereo f32 PCM.
//!
//! Unlike Windows Media Foundation this needs no OS codecs, so it behaves identically on Windows and under
//! Wine / Proton (where MF decoding is commonly missing or broken). Supports MP3, AAC (ADTS / M4A), ALAC, FLAC,
//! WAV, and OGG Vorbis. Formats it can't handle (e.g. Opus, WMA) are reported as [`DecodeError::Unsupported`]
//! so callers can fall back to `ffmpeg` / Media Foundation.

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use rubato::{FftFixedIn, Resampler};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, CodecParameters, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::audio::{INTERNAL_RATE, PcmRing, clamp_radio_seek_ms};

/// Consecutive undecodable packets tolerated before giving up on a source.
const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 200;
const RESAMPLER_CHUNK_FRAMES: usize = 1024;

#[derive(Debug)]
pub enum DecodeError {
    /// Nothing was played (unknown container/codec or unreadable data); another decoder may be tried.
    Unsupported(String),
    /// Playback had already started when decoding failed.
    Failed(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(e) => write!(f, "unsupported: {e}"),
            Self::Failed(e) => write!(f, "failed: {e}"),
        }
    }
}

/// Decodes `source` into `ring`. Returns `Ok(true)` at natural end of stream, `Ok(false)` if interrupted by
/// `stop` / generation change. Stores the track duration in `dur_out_ms` (if known) and the clamped Radio Clock
/// seek offset in `seek_out_ms`.
#[allow(clippy::too_many_arguments)]
pub fn decode_with_symphonia(
    source: Box<dyn MediaSource>,
    ext_hint: Option<&str>,
    mime_hint: Option<&str>,
    seek_ms: u64,
    ring: &PcmRing,
    my_gen: u32,
    stop: &AtomicBool,
    dur_out_ms: &AtomicU64,
    seek_out_ms: &AtomicU64,
) -> Result<bool, DecodeError> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(e) = ext_hint {
        hint.with_extension(e);
    }
    if let Some(m) = mime_hint {
        hint.mime_type(m);
    }
    let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
        .map_err(|e| DecodeError::Unsupported(format!("probe: {e}")))?;
    let mut format = probed.format;

    let (mut track_id, params) = select_track(format.as_ref()).ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
    let mut decoder = make_decoder(&params).map_err(DecodeError::Unsupported)?;

    let dur_ms = track_duration_ms(&params);
    if dur_ms > 0 {
        dur_out_ms.store(dur_ms, Ordering::Relaxed);
    }
    let mut clamped_seek = clamp_radio_seek_ms(seek_ms, dur_ms);
    if clamped_seek > 0 {
        let time = Time::new(clamped_seek / 1000, (clamped_seek % 1000) as f64 / 1000.0);
        match format.seek(SeekMode::Coarse, SeekTo::Time { time, track_id: Some(track_id) }) {
            Ok(seeked) => {
                decoder.reset();
                if let Some(tb) = params.time_base {
                    let t = tb.calc_time(seeked.actual_ts);
                    clamped_seek = t.seconds * 1000 + (t.frac * 1000.0) as u64;
                }
            }
            Err(e) => {
                tracing::debug!("custom-radio: seek to {clamped_seek} ms failed ({e}), playing from start");
                clamped_seek = 0;
            }
        }
    }
    seek_out_ms.store(clamped_seek, Ordering::Release);

    let interrupted = || stop.load(Ordering::Acquire) || ring.generation() != my_gen;
    let fail = |produced: bool, msg: String| {
        if produced { DecodeError::Failed(msg) } else { DecodeError::Unsupported(msg) }
    };

    let mut out = StereoOut::default();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut produced = false;
    let mut bad_packets = 0u32;

    loop {
        if interrupted() {
            return Ok(false);
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => {
                // Chained streams (e.g. OGG radio) may switch tracks / codec parameters mid-stream.
                let (id, p) = select_track(format.as_ref()).ok_or_else(|| fail(produced, "no audio track after reset".into()))?;
                track_id = id;
                decoder = make_decoder(&p).map_err(|e| fail(produced, e))?;
                continue;
            }
            Err(e) => return Err(fail(produced, format!("read packet: {e}"))),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                bad_packets = 0;
                if buf.frames() == 0 {
                    continue;
                }
                let spec = *buf.spec();
                let needed = buf.capacity() * spec.channels.count();
                let sb = match &mut sample_buf {
                    Some(sb) if sb.capacity() >= needed => sb,
                    slot => slot.insert(SampleBuffer::new(buf.capacity() as u64, spec)),
                };
                sb.copy_interleaved_ref(buf);
                if !out.push(sb.samples(), spec.channels.count(), spec.rate, ring, my_gen, stop) {
                    return Ok(false);
                }
                produced = true;
            }
            Err(SymphoniaError::DecodeError(_) | SymphoniaError::IoError(_)) => {
                bad_packets += 1;
                if bad_packets >= MAX_CONSECUTIVE_DECODE_ERRORS {
                    return Err(fail(produced, "too many consecutive corrupt packets".into()));
                }
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder = make_decoder(&params).map_err(|e| fail(produced, e))?;
            }
            Err(e) => return Err(fail(produced, format!("decode: {e}"))),
        }
    }

    if !produced {
        return Err(DecodeError::Unsupported("no decodable audio".into()));
    }
    if !out.flush(ring, my_gen, stop) {
        return Ok(false);
    }
    Ok(true)
}

fn select_track(format: &dyn FormatReader) -> Option<(u32, CodecParameters)> {
    format
        .default_track()
        .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .or_else(|| format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL))
        .map(|t| (t.id, t.codec_params.clone()))
}

fn make_decoder(params: &CodecParameters) -> Result<Box<dyn Decoder>, String> {
    symphonia::default::get_codecs()
        .make(params, &DecoderOptions::default())
        .map_err(|e| format!("codec: {e}"))
}

fn track_duration_ms(params: &CodecParameters) -> u64 {
    match (params.time_base, params.n_frames) {
        (Some(tb), Some(n)) => {
            let t = tb.calc_time(n);
            t.seconds * 1000 + (t.frac * 1000.0) as u64
        }
        (None, Some(n)) => params.sample_rate.filter(|&r| r > 0).map_or(0, |r| n * 1000 / r as u64),
        _ => 0,
    }
}

/// Converts decoded interleaved PCM of any channel count / sample rate into 48 kHz stereo and pushes it to the ring.
#[derive(Default)]
struct StereoOut {
    in_rate: u32,
    resampler: Option<FftFixedIn<f32>>,
    pending: [Vec<f32>; 2],
    /// Resampler latency (output frames) still to be discarded so tracks start without a silent gap.
    trim_frames: usize,
    interleaved: Vec<f32>,
}

impl StereoOut {
    fn push(&mut self, samples: &[f32], channels: usize, rate: u32, ring: &PcmRing, my_gen: u32, stop: &AtomicBool) -> bool {
        if channels == 0 || rate == 0 {
            return true;
        }
        if rate != self.in_rate {
            if !self.flush(ring, my_gen, stop) {
                return false;
            }
            self.configure(rate);
        }
        for frame in samples.chunks_exact(channels) {
            let (l, r) = match channels {
                1 => (frame[0], frame[0]),
                2 => (frame[0], frame[1]),
                // Surround: keep front L/R and fold in the centre channel so vocals aren't lost.
                _ => {
                    const C: f32 = std::f32::consts::FRAC_1_SQRT_2;
                    const NORM: f32 = 1.0 / (1.0 + C);
                    ((frame[0] + C * frame[2]) * NORM, (frame[1] + C * frame[2]) * NORM)
                }
            };
            self.pending[0].push(l);
            self.pending[1].push(r);
        }
        self.drain(ring, my_gen, stop, false)
    }

    fn configure(&mut self, rate: u32) {
        self.in_rate = rate;
        self.pending[0].clear();
        self.pending[1].clear();
        self.resampler = None;
        self.trim_frames = 0;
        if rate != INTERNAL_RATE {
            match FftFixedIn::<f32>::new(rate as usize, INTERNAL_RATE as usize, RESAMPLER_CHUNK_FRAMES, 2, 2) {
                Ok(r) => {
                    self.trim_frames = r.output_delay();
                    self.resampler = Some(r);
                }
                Err(e) => tracing::warn!("custom-radio: resampler {rate}->{INTERNAL_RATE} Hz unavailable ({e})"),
            }
        }
    }

    /// Pushes all remaining buffered audio (including the resampler tail).
    fn flush(&mut self, ring: &PcmRing, my_gen: u32, stop: &AtomicBool) -> bool {
        self.drain(ring, my_gen, stop, true)
    }

    fn drain(&mut self, ring: &PcmRing, my_gen: u32, stop: &AtomicBool, final_flush: bool) -> bool {
        if self.resampler.is_none() {
            let [l, r] = &mut self.pending;
            self.interleaved.clear();
            self.interleaved.extend(l.iter().zip(r.iter()).flat_map(|(&a, &b)| [a, b]));
            l.clear();
            r.clear();
            return self.interleaved.is_empty() || ring.push_blocking(&self.interleaved, my_gen, stop);
        }

        loop {
            let Some(resampler) = self.resampler.as_mut() else { return true };
            let need = resampler.input_frames_next();
            let have = self.pending[0].len();
            let (result, last) = if have >= need {
                (resampler.process(&[&self.pending[0][..need], &self.pending[1][..need]], None), false)
            } else if final_flush && have > 0 {
                (resampler.process_partial(Some(&[&self.pending[0][..], &self.pending[1][..]]), None), false)
            } else if final_flush {
                // An empty partial call drains the resampler's internal delay line.
                (resampler.process_partial(None::<&[Vec<f32>]>, None), true)
            } else {
                return true;
            };
            let used = need.min(have);
            self.pending[0].drain(..used);
            self.pending[1].drain(..used);

            match result {
                Ok(out) => {
                    let frames = out[0].len().min(out[1].len());
                    let skip = self.trim_frames.min(frames);
                    self.trim_frames -= skip;
                    self.interleaved.clear();
                    self.interleaved
                        .extend(out[0][skip..frames].iter().zip(&out[1][skip..frames]).flat_map(|(&a, &b)| [a, b]));
                    if !self.interleaved.is_empty() && !ring.push_blocking(&self.interleaved, my_gen, stop) {
                        return false;
                    }
                }
                Err(e) => tracing::warn!("custom-radio: resample error ({e})"),
            }
            if last {
                self.resampler = None;
                self.in_rate = 0;
                return true;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// In-memory byte pipe: lets a network reader thread feed a non-seekable `symphonia` source.

pub struct PipeWriter {
    tx: SyncSender<Vec<u8>>,
}

pub struct PipeReader {
    rx: Mutex<Receiver<Vec<u8>>>,
    cur: Vec<u8>,
    pos: usize,
}

/// Creates a bounded byte pipe holding at most `max_chunks` pending writes (back-pressure for the writer).
pub fn byte_pipe(max_chunks: usize) -> (PipeWriter, PipeReader) {
    let (tx, rx) = sync_channel(max_chunks);
    (PipeWriter { tx }, PipeReader { rx: Mutex::new(rx), cur: Vec::new(), pos: 0 })
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.tx
            .send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "decoder closed"))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.cur.len() {
            let next = self.rx.get_mut().unwrap_or_else(|e| e.into_inner()).recv();
            match next {
                Ok(chunk) => {
                    self.cur = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.cur.len() - self.pos);
        buf[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ADTS normalizer: symphonia's ADTS reader only accepts MPEG-4 headers without CRC (`FF F1`), but many AAC radio
// streams use MPEG-2 headers (`FF F9`) and/or CRC-protected frames (`FF F0` / `FF F8`). The AAC payload is identical,
// so we rewrite each frame header to `FF F1` (dropping the 2-byte CRC) while walking frame boundaries.

const ADTS_HEADER_LEN: usize = 7;

pub struct AdtsNormalizer<R> {
    inner: R,
    inbuf: Vec<u8>,
    out: Vec<u8>,
    out_pos: usize,
    eof: bool,
}

impl<R: Read> AdtsNormalizer<R> {
    pub fn new(inner: R) -> Self {
        Self { inner, inbuf: Vec::with_capacity(16 * 1024), out: Vec::with_capacity(8 * 1024), out_pos: 0, eof: false }
    }

    fn next_frame(&mut self) -> io::Result<bool> {
        loop {
            match self.inbuf.windows(2).position(|w| w[0] == 0xFF && w[1] & 0xF6 == 0xF0) {
                Some(i) => {
                    self.inbuf.drain(..i);
                }
                None => {
                    let keep = usize::from(self.inbuf.last() == Some(&0xFF));
                    let len = self.inbuf.len();
                    self.inbuf.drain(..len - keep);
                }
            }

            if self.inbuf.len() >= ADTS_HEADER_LEN {
                let h = &self.inbuf;
                let hdr_len = if h[1] & 0x01 == 0 { ADTS_HEADER_LEN + 2 } else { ADTS_HEADER_LEN };
                let frame_len =
                    ((usize::from(h[3]) & 0x03) << 11) | (usize::from(h[4]) << 3) | (usize::from(h[5]) >> 5);
                if frame_len <= hdr_len {
                    // False sync inside payload data.
                    self.inbuf.drain(..1);
                    continue;
                }
                if self.inbuf.len() >= frame_len {
                    let new_len = ADTS_HEADER_LEN + frame_len - hdr_len;
                    let mut hdr = [0u8; ADTS_HEADER_LEN];
                    hdr.copy_from_slice(&self.inbuf[..ADTS_HEADER_LEN]);
                    hdr[1] = 0xF1;
                    hdr[3] = (hdr[3] & !0x03) | ((new_len >> 11) & 0x03) as u8;
                    hdr[4] = ((new_len >> 3) & 0xFF) as u8;
                    hdr[5] = (hdr[5] & 0x1F) | (((new_len & 0x07) as u8) << 5);
                    self.out.extend_from_slice(&hdr);
                    self.out.extend_from_slice(&self.inbuf[hdr_len..frame_len]);
                    self.inbuf.drain(..frame_len);
                    return Ok(true);
                }
            }

            if self.eof {
                return Ok(false);
            }
            let mut chunk = [0u8; 8192];
            let n = self.inner.read(&mut chunk)?;
            if n == 0 {
                self.eof = true;
            }
            self.inbuf.extend_from_slice(&chunk[..n]);
        }
    }
}

impl<R: Read> Read for AdtsNormalizer<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.out_pos >= self.out.len() {
            self.out.clear();
            self.out_pos = 0;
            if !self.next_frame()? {
                return Ok(0);
            }
        }
        let n = buf.len().min(self.out.len() - self.out_pos);
        buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}

/// Whether a stream `Content-Type` denotes raw ADTS AAC (`audio/aac`, `audio/aacp`, `audio/x-aac`, ...).
pub fn is_adts_mime(mime: &str) -> bool {
    let m = mime.to_ascii_lowercase();
    m.starts_with("audio/") && m.contains("aac")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::Arc;

    fn wav_bytes(sample_rate: u32, channels: u16, seconds: f32) -> Vec<u8> {
        let frames = (sample_rate as f32 * seconds) as usize;
        let data_bytes = (frames * channels as usize * 2) as u32;
        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&(sample_rate * channels as u32 * 2).to_le_bytes());
        buf.extend_from_slice(&(channels * 2).to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / sample_rate as f32).sin() * 16000.0) as i16;
            for _ in 0..channels {
                buf.extend_from_slice(&s.to_le_bytes());
            }
        }
        buf
    }

    /// Runs the decoder while a consumer thread drains the ring (so sources longer than the ring don't block).
    fn decode_all(source: Box<dyn MediaSource>, ext: Option<&str>, seek_ms: u64) -> (Result<bool, DecodeError>, Vec<f32>, u64, u64) {
        let ring = PcmRing::new();
        let stop = Arc::new(AtomicBool::new(false));
        let dur = AtomicU64::new(0);
        let seek = AtomicU64::new(0);
        let done = Arc::new(AtomicBool::new(false));
        let consumer = {
            let (ring, done) = (Arc::clone(&ring), Arc::clone(&done));
            std::thread::spawn(move || {
                let mut all = Vec::new();
                let mut tmp = vec![0.0f32; 8192];
                loop {
                    let finished = done.load(Ordering::Acquire);
                    let n = ring.pop_into(&mut tmp);
                    all.extend_from_slice(&tmp[..n]);
                    if n == 0 {
                        if finished {
                            return all;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
            })
        };
        let res = decode_with_symphonia(source, ext, None, seek_ms, &ring, ring.generation(), &stop, &dur, &seek);
        done.store(true, Ordering::Release);
        let pcm = consumer.join().unwrap();
        (res, pcm, dur.load(Ordering::Relaxed), seek.load(Ordering::Relaxed))
    }

    #[test]
    fn resamples_mono_44k_to_48k_stereo_with_radio_clock_seek() {
        let bytes = wav_bytes(44_100, 1, 9.0);
        let (res, pcm, dur, seek) = decode_all(Box::new(Cursor::new(bytes)), Some("wav"), 5_000);
        assert!(matches!(res, Ok(true)), "{res:?}");
        assert!((8_990..=9_010).contains(&dur), "dur={dur}");
        assert!((4_950..=5_050).contains(&seek), "seek={seek}");

        let frames = pcm.len() / 2;
        let expected = (9_000 - seek) as usize * 48;
        assert!(frames.abs_diff(expected) < expected / 50, "frames={frames} expected~{expected}");
        let peak = pcm.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(peak > 0.4 && peak < 0.6, "peak={peak}");
        assert!(pcm.chunks_exact(2).all(|f| f[0] == f[1]), "mono must be duplicated to both channels");
    }

    #[test]
    fn decodes_non_seekable_stream_through_byte_pipe() {
        let (mut writer, reader) = byte_pipe(4);
        let bytes = wav_bytes(48_000, 2, 1.0);
        let feeder = std::thread::spawn(move || {
            for chunk in bytes.chunks(8192) {
                writer.write_all(chunk).unwrap();
            }
        });
        let source = symphonia::core::io::ReadOnlySource::new(reader);
        let (res, pcm, _, seek) = decode_all(Box::new(source), None, 0);
        feeder.join().unwrap();
        assert!(matches!(res, Ok(true)), "{res:?}");
        assert_eq!(seek, 0);
        assert_eq!(pcm.len(), 48_000 * 2, "48 kHz stereo input must pass through unchanged");
    }

    fn adts_header(second_byte: u8, frame_len: usize) -> Vec<u8> {
        // AAC-LC, 44.1 kHz (index 4), stereo, buffer fullness 0x7FF, 1 raw block.
        let mut h = vec![0xFF, second_byte, 0x50, 0x80, 0, 0x1F, 0xFC];
        h[3] |= ((frame_len >> 11) & 0x03) as u8;
        h[4] = ((frame_len >> 3) & 0xFF) as u8;
        h[5] |= ((frame_len & 0x07) as u8) << 5;
        h
    }

    #[test]
    fn adts_normalizer_rewrites_mpeg2_and_crc_frames_to_mpeg4() {
        let mut input = vec![0x12, 0x34, 0xFF]; // leading junk (incl. a stray 0xFF) before the first sync
        input.extend(adts_header(0xF9, 7 + 5)); // MPEG-2, no CRC
        input.extend([1, 2, 3, 4, 5]);
        input.extend(adts_header(0xF8, 9 + 3)); // MPEG-2, with CRC
        input.extend([0xAA, 0xBB, 6, 7, 8]);
        input.extend(adts_header(0xF1, 7 + 2)); // already MPEG-4, no CRC
        input.extend([9, 10]);

        let mut out = Vec::new();
        AdtsNormalizer::new(Cursor::new(input)).read_to_end(&mut out).unwrap();

        let mut expected = adts_header(0xF1, 12);
        expected.extend([1, 2, 3, 4, 5]);
        expected.extend(adts_header(0xF1, 10));
        expected.extend([6, 7, 8]);
        expected.extend(adts_header(0xF1, 9));
        expected.extend([9, 10]);
        assert_eq!(out, expected);
    }

    #[test]
    fn unknown_data_is_reported_as_unsupported_for_fallback() {
        let garbage: Vec<u8> = (0..64 * 1024u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let (res, pcm, _, _) = decode_all(Box::new(Cursor::new(garbage)), Some("opus"), 0);
        assert!(matches!(res, Err(DecodeError::Unsupported(_))), "{res:?}");
        assert!(pcm.is_empty());
    }
}
