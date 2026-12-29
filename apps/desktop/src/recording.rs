//! Microphone capture for speech-to-text dictation. Pure client-side: records
//! into memory, hands the compressed Ogg Opus bytes to the caller, and drops everything when
//! the call ends — nothing touches disk.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, SupportedStreamConfig};

/// The sample rate the server expects whisper input at. Whisper resamples
/// internally; 16 kHz mono is also an Opus-supported rate, so the capture
/// is downmixed to it before encoding (see OPUS_BITRATE).
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Recording longer than this is pointless for dictation; the compressed
/// take stays far under the server's 4 MB audio cap either way.
pub const MAX_RECORD_SECONDS: u64 = 120;

pub struct Recorder {
    // Held only to keep the stream alive; dropped with the recorder.
    _stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    sampled_to: Arc<Mutex<usize>>,
    source_rate: u32,
    error: Arc<Mutex<Option<String>>>,
}

impl Recorder {
    /// Open the default input and start capture. On macOS the first open
    /// raises the system microphone-permission prompt; if the user denies
    /// it, opening the device fails and the error names the fix.
    pub fn start() -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .context("No microphone found on this device.")?;
        let config: SupportedStreamConfig = device
            .default_input_config()
            .context("Could not read the microphone's default format.")?;

        let source_rate = config.sample_rate().0;
        let channels = config.channels();
        let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
        let error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let stream = match config.sample_format() {
            SampleFormat::F32 => {
                let samples = samples.clone();
                let error = error.clone();
                device.build_input_stream(
                    &config.into(),
                    move |data: &[f32], _| push_mono(&samples, data.iter().copied(), channels),
                    move |err| *error.lock().unwrap() = Some(err.to_string()),
                    None,
                )
            }
            SampleFormat::I16 => {
                let samples = samples.clone();
                let error = error.clone();
                device.build_input_stream(
                    &config.into(),
                    move |data: &[i16], _| {
                        push_mono(
                            &samples,
                            data.iter().map(|&s| f32::from(s) / 32768.0),
                            channels,
                        )
                    },
                    move |err| *error.lock().unwrap() = Some(err.to_string()),
                    None,
                )
            }
            SampleFormat::U16 => {
                let samples = samples.clone();
                let error = error.clone();
                device.build_input_stream(
                    &config.into(),
                    move |data: &[u16], _| {
                        push_mono(
                            &samples,
                            data.iter().map(|&s| f32::from(s) / 32768.0 - 1.0),
                            channels,
                        )
                    },
                    move |err| *error.lock().unwrap() = Some(err.to_string()),
                    None,
                )
            }
            _ => {
                bail!("Microphone uses an unsupported sample format.")
            }
        }
        .context("Could not start recording (microphone access denied?)")?;

        stream.play().context("Could not start recording.")?;

        Ok(Self {
            _stream: stream,
            samples,
            sampled_to: Arc::new(Mutex::new(0)),
            source_rate,
            error,
        })
    }

    /// Peak absolute sample since the last call, 0..1 (0 when nothing new
    /// arrived). Advances a cursor over the captured samples, so the UI can
    /// sample the live level without the capture callback doing extra work.
    pub fn take_level(&self) -> f32 {
        let samples = self.samples.lock().unwrap();
        let mut sampled_to = self.sampled_to.lock().unwrap();
        let start = (*sampled_to).min(samples.len());
        let peak = samples[start..]
            .iter()
            .fold(0.0f32, |peak, &s| peak.max(s.abs()));
        *sampled_to = samples.len();
        peak
    }

    /// Stop capture and encode the take as Ogg Opus at 32 kbps.
    pub fn stop_into_opus(self) -> Result<Vec<u8>> {
        drop(self._stream);
        if let Some(err) = self.error.lock().unwrap().take() {
            bail!("Recording stopped early: {err}");
        }
        let samples = std::mem::take(&mut *self.samples.lock().unwrap());
        let mono16 = resample_to(&samples, self.source_rate, TARGET_SAMPLE_RATE);
        encode_opus(&mono16)
    }
}

/// Downmix interleaved frames to mono in the capture callback. The callback
/// runs on the capture thread, so this must stay allocation-free apart from
/// the push.
fn push_mono(samples: &Arc<Mutex<Vec<f32>>>, frames: impl Iterator<Item = f32>, channels: u16) {
    let channels = channels.max(1) as usize;
    let mut buf = samples.lock().unwrap();
    for (i, s) in frames.enumerate() {
        if i % channels == 0 {
            buf.push(s);
        }
    }
}

/// Linear-interpolation resample to `target` Hz. Input is native-rate mono.
fn resample_to(samples: &[f32], source_rate: u32, target: u32) -> Vec<i16> {
    if samples.is_empty() || source_rate == 0 {
        return Vec::new();
    }
    if source_rate == target {
        return samples
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
    }
    let ratio = f64::from(source_rate) / f64::from(target);
    let out_len = (samples.len() as f64 / ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos as usize;
        let frac = (pos - idx as f64) as f32;
        let a = samples[idx];
        let b = samples.get(idx + 1).copied().unwrap_or(a);
        let s = a + (b - a) * frac;
        out.push((s.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

/// Opus bitrate for dictation: 32 kbps mono is comfortably intelligible
/// for Whisper and matches the Android recorder, so a 2-minute take is
/// ~0.5 MB instead of the ~3.8 MB an uncompressed WAV would be.
const OPUS_BITRATE: i32 = 32_000;

/// Encode 16 kHz mono samples as Ogg Opus at 32 kbps. Opus only accepts
/// 8/12/16/24/48 kHz, so 16 kHz wideband covers a voice comfortably.
fn encode_opus(samples: &[i16]) -> Result<Vec<u8>> {
    let mut encoder = opus::Encoder::new(
        TARGET_SAMPLE_RATE,
        opus::Channels::Mono,
        opus::Application::Audio,
    )
    .context("Could not initialize the speech encoder.")?;
    encoder
        .set_bitrate(opus::Bitrate::Bits(OPUS_BITRATE))
        .context("Could not set the speech encoder bitrate.")?;
    // 20 ms frames: a sane packet count over a long take.
    let frame = (TARGET_SAMPLE_RATE / 50) as usize;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut chunk_start = 0;
    while chunk_start < samples.len() {
        let chunk_end = (chunk_start + frame).min(samples.len());
        let mut padded = vec![0i16; frame];
        padded[..chunk_end - chunk_start].copy_from_slice(&samples[chunk_start..chunk_end]);
        let mut out = [0u8; 4096];
        let n = encoder
            .encode(&padded, &mut out)
            .context("Speech encoding failed.")?;
        packets.push(out[..n].to_vec());
        chunk_start = chunk_end;
    }
    Ok(mux_ogg_opus(packets))
}

/// Wrap Opus packets in an Ogg container. Page headers plus the OpusHead
/// and OpusTags packets come first; audio pages carry ~4 KB each and
/// chain through the granule count (each page's last packet ends 20 ms
/// after the previous page) and page sequence.
fn mux_ogg_opus(packets: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut sequence: u32 = 0;
    // OpusHead: version 1, mono, 16 kHz, no mapping. The input sample
    // rate the decoder cares about is the 48 kHz output rate.
    let mut head: Vec<u8> = Vec::new();
    head.extend_from_slice(b"OpusHead");
    head.push(1); // version
    head.push(1); // channels
    head.extend_from_slice(&0u16.to_le_bytes()); // pre-skip
    head.extend_from_slice(&48_000u32.to_le_bytes()); // output sample rate
    head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    head.push(0); // channel mapping family
    write_ogg_page(&mut out, &mut sequence, 0, 0x02, &head);
    // OpusTags: vendor string only, no comments.
    let mut tags: Vec<u8> = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    tags.extend_from_slice(&7u32.to_le_bytes());
    tags.extend_from_slice(b"console");
    tags.extend_from_slice(&0u32.to_le_bytes()); // comment count
    write_ogg_page(&mut out, &mut sequence, 0, 0x00, &tags);
    let mut granule: u64 = 0;
    let mut packets_in_page: u64 = 0;
    let mut buf: Vec<u8> = Vec::new();
    let mut segments: Vec<u8> = Vec::new();
    for packet in &packets {
        let mut segment_lengths: Vec<u8> = Vec::new();
        let mut rest: &[u8] = packet;
        while rest.len() > 255 {
            segment_lengths.push(255);
            rest = &rest[255..];
        }
        segment_lengths.push(rest.len() as u8);
        buf.extend_from_slice(packet);
        segments.extend_from_slice(&segment_lengths);
        packets_in_page += 1;
        if buf.len() >= 4096 {
            granule += 960 * (packets_in_page as u64);
            write_ogg_page_with_segments(&mut out, &mut sequence, granule, 0x00, &buf, &segments);
            packets_in_page = 0;
            buf.clear();
            segments.clear();
        }
    }
    if !buf.is_empty() || packets.is_empty() {
        granule += 960 * packets_in_page.max(1);
        write_ogg_page_with_segments(&mut out, &mut sequence, granule, 0x04, &buf, &segments);
        buf.clear();
        segments.clear();
    }
    out
}

/// One Ogg page holding `body` whole. `flags` is the header-type byte:
/// 0x02 begins a stream, 0x04 ends one. The CRC covers the whole page
/// with the CRC field zeroed, so it is filled in after assembly.
fn write_ogg_page_with_segments(
    out: &mut Vec<u8>,
    sequence: &mut u32,
    granule: u64,
    flags: u8,
    body: &[u8],
    seg_table: &[u8],
) {
    const SERIAL: u32 = 0x434f_4e53; // "CONS", arbitrary for a one-shot file.
    let segments: &[u8] = seg_table;
    let mut page: Vec<u8> = Vec::with_capacity(27 + segments.len() + body.len());
    page.extend_from_slice(b"OggS");
    page.push(0); // version
    page.push(flags);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&SERIAL.to_le_bytes());
    page.extend_from_slice(&sequence.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes()); // CRC, filled below
    page.push(segments.len() as u8);
    page.extend_from_slice(&segments);
    page.extend_from_slice(body);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&page);
    *sequence += 1;
}

/// One Ogg page holding a single packet (`body`): lacing is computed
/// from the body the way any one-packet page needs it.
fn write_ogg_page(out: &mut Vec<u8>, sequence: &mut u32, granule: u64, flags: u8, body: &[u8]) {
    let mut segments: Vec<u8> = Vec::new();
    let mut rest = body;
    while rest.len() > 255 {
        segments.push(255);
        rest = &rest[255..];
    }
    segments.push(rest.len() as u8);
    write_ogg_page_with_segments(out, sequence, granule, flags, body, &segments);
}

/// Ogg CRC-32: polynomial 0x04c11db7, no reflection, no final xor.
fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = (crc << 1)
                ^ if crc & 0x8000_0000 != 0 {
                    0x04c11db7
                } else {
                    0
                };
        }
    }
    crc
}
