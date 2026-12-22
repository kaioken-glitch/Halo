//! Playback engine: downloads /api/stream/<id> from lb-server, decodes with Symphonia,
//! resamples to the device rate, and plays through cpal.
//!
//! Usage:
//!   let player = Player::new("http://127.0.0.1:3001")?;
//!   player.play("tvTRZJ-4EyI");        // or player.play_url("/api/stream/<id>", 0.0)
//!   player.pause(); player.resume(); player.seek(30.0); player.set_volume(0.7);
//!   if player.take_ended() { /* advance the queue */ }

use std::collections::VecDeque;
use std::io::{Cursor, ErrorKind, Read};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::dsp::Dsp;

struct Shared {
    /// Interleaved f32 samples at the device rate and channel count.
    buf: Mutex<VecDeque<f32>>,
    playing: AtomicBool,
    volume: AtomicU32,
    eq: [AtomicU32; 5],
    normalize: AtomicBool,
    played_frames: AtomicU64,
    start_ms: AtomicU64,
    duration_ms: AtomicU64,
    generation: AtomicU64,
    decoding_done: AtomicBool,
    ended: AtomicBool,
    error: Mutex<Option<String>>,
    url: Mutex<Option<String>>,
    rate: u32,
    channels: usize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct Player {
    shared: Arc<Shared>,
    base: String,
    /// Dropping this ends the stream thread, releasing the device.
    _keep_open: mpsc::Sender<()>,
}

impl Drop for Player {
    fn drop(&mut self) {
        // Stops any decode thread still feeding this player.
        self.stop();
    }
}

/// Names of the available output devices.
pub fn output_devices() -> Vec<String> {
    cpal::default_host()
        .output_devices()
        .map(|list| list.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

impl Player {
    pub fn new(server: &str) -> Result<Self, String> {
        Self::with_device(server, None)
    }

    /// `None`, or a device that has been unplugged, means the system default.
    pub fn with_device(server: &str, device_name: Option<String>) -> Result<Self, String> {
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let (tx, rx) = mpsc::channel::<Result<Arc<Shared>, String>>();
        // The cpal stream is not Send, so it lives on its own thread for the app's lifetime.
        std::thread::spawn(move || {
            let host = cpal::default_host();
            let named = device_name.and_then(|want| {
                host.output_devices()
                    .ok()?
                    .find(|d| d.name().is_ok_and(|n| n == want))
            });
            let Some(device) = named.or_else(|| host.default_output_device()) else {
                let _ = tx.send(Err("no audio output device found".into()));
                return;
            };
            let cfg = match device.default_output_config() {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Err(format!("output config: {e}")));
                    return;
                }
            };
            let shared = Arc::new(Shared {
                buf: Mutex::new(VecDeque::new()),
                playing: AtomicBool::new(false),
                volume: AtomicU32::new(1.0f32.to_bits()),
                eq: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
                normalize: AtomicBool::new(false),
                played_frames: AtomicU64::new(0),
                start_ms: AtomicU64::new(0),
                duration_ms: AtomicU64::new(0),
                generation: AtomicU64::new(0),
                decoding_done: AtomicBool::new(false),
                ended: AtomicBool::new(false),
                error: Mutex::new(None),
                url: Mutex::new(None),
                rate: cfg.sample_rate().0,
                channels: cfg.channels() as usize,
            });
            let sc = cfg.config();
            let stream = match cfg.sample_format() {
                SampleFormat::F32 => build::<f32>(&device, &sc, shared.clone()),
                SampleFormat::I16 => build::<i16>(&device, &sc, shared.clone()),
                SampleFormat::U16 => build::<u16>(&device, &sc, shared.clone()),
                other => Err(format!("unsupported sample format {other:?}")),
            };
            match stream {
                Ok(s) => {
                    if let Err(e) = s.play() {
                        let _ = tx.send(Err(format!("stream play: {e}")));
                        return;
                    }
                    let _ = tx.send(Ok(shared));
                    // Returns once the Player is dropped; `s` is then dropped too.
                    let _ = keep_rx.recv();
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        });
        let shared = rx.recv().map_err(|e| e.to_string())??;
        Ok(Self {
            shared,
            base: server.trim_end_matches('/').to_string(),
            _keep_open: keep_tx,
        })
    }

    /// Play a track by YouTube id (starts from 0:00).
    pub fn play(&self, youtube_id: &str) {
        self.play_url(&format!("/api/stream/{youtube_id}"), 0.0);
    }

    /// Play a URL or a server-relative path like `/api/stream/<id>`.
    pub fn play_url(&self, url: &str, start_secs: f64) {
        let full = if url.starts_with('/') {
            format!("{}{}", self.base, url)
        } else {
            url.to_string()
        };
        let sh = &self.shared;
        let gen = sh.generation.fetch_add(1, SeqCst) + 1;
        lock(&sh.buf).clear();
        sh.played_frames.store(0, SeqCst);
        sh.start_ms.store((start_secs.max(0.0) * 1000.0) as u64, SeqCst);
        sh.duration_ms.store(0, SeqCst);
        sh.decoding_done.store(false, SeqCst);
        sh.ended.store(false, SeqCst);
        *lock(&sh.error) = None;
        *lock(&sh.url) = Some(full.clone());
        sh.playing.store(true, SeqCst);

        let sh2 = self.shared.clone();
        std::thread::spawn(move || {
            if let Err(e) = decode_job(&sh2, &full, start_secs.max(0.0), gen) {
                if alive(&sh2, gen) {
                    eprintln!("audio: {e}");
                    *lock(&sh2.error) = Some(e);
                    sh2.ended.store(true, SeqCst);
                }
            }
        });
    }

    pub fn prefetch(&self, youtube_id: &str) {
        let url = format!("{}/api/prefetch/{}", self.base, youtube_id);
        std::thread::spawn(move || {
            let _ = ureq::post(&url).call();
        });
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, SeqCst);
    }
    pub fn resume(&self) {
        self.shared.playing.store(true, SeqCst);
    }
    pub fn toggle(&self) {
        let p = self.shared.playing.load(SeqCst);
        self.shared.playing.store(!p, SeqCst);
    }
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(SeqCst)
    }

    pub fn stop(&self) {
        self.shared.generation.fetch_add(1, SeqCst);
        lock(&self.shared.buf).clear();
        self.shared.playing.store(false, SeqCst);
    }

    /// Seek by restarting the decode at `secs` (the server serves from its disk cache).
    pub fn seek(&self, secs: f64) {
        let url = lock(&self.shared.url).clone();
        if let Some(url) = url {
            let was_playing = self.shared.playing.load(SeqCst);
            self.play_url(&url, secs);
            self.shared.playing.store(was_playing, SeqCst);
        }
    }

    /// 0.0 ..= 1.0
    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.0).to_bits(), SeqCst);
    }

    /// Gain in dB for each of `EQ_BANDS`.
    pub fn set_equalizer(&self, gains: [f32; 5]) {
        for (slot, g) in self.shared.eq.iter().zip(gains) {
            slot.store(g.clamp(-12.0, 12.0).to_bits(), SeqCst);
        }
    }

    pub fn set_normalize(&self, on: bool) {
        self.shared.normalize.store(on, SeqCst);
    }

    pub fn position_secs(&self) -> f64 {
        let sh = &self.shared;
        sh.start_ms.load(SeqCst) as f64 / 1000.0
            + sh.played_frames.load(SeqCst) as f64 / sh.rate as f64
    }

    /// 0.0 until the file has been opened.
    pub fn duration_secs(&self) -> f64 {
        self.shared.duration_ms.load(SeqCst) as f64 / 1000.0
    }

    /// True once per track, when it finished (or failed). Call every UI frame; advance the queue on true.
    pub fn take_ended(&self) -> bool {
        self.shared.ended.swap(false, SeqCst)
    }

    pub fn last_error(&self) -> Option<String> {
        lock(&self.shared.error).clone()
    }
}

// ───────────────────────────── output stream ─────────────────────────────

fn build<T>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    sh: Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = sh.channels;
    let mut dsp = Dsp::new(sh.rate, ch);
    device
        .build_output_stream(
            cfg,
            move |data: &mut [T], _| fill(data, ch, &sh, &mut dsp),
            |e| eprintln!("audio stream error: {e}"),
            None,
        )
        .map_err(|e| format!("build stream: {e}"))
}

fn fill<T: SizedSample + FromSample<f32>>(data: &mut [T], ch: usize, sh: &Shared, dsp: &mut Dsp) {
    let silence = T::from_sample(0.0f32);
    if !sh.playing.load(SeqCst) {
        data.fill(silence);
        return;
    }
    let vol = f32::from_bits(sh.volume.load(SeqCst));
    let mut got = 0usize;
    let normalize = sh.normalize.load(SeqCst);
    dsp.set_gains(std::array::from_fn(|i| {
        f32::from_bits(sh.eq[i].load(SeqCst))
    }));
    {
        let mut buf = lock(&sh.buf);
        for (i, s) in data.iter_mut().enumerate() {
            match buf.pop_front() {
                Some(v) => {
                    *s = T::from_sample(dsp.process(i % ch.max(1), v, normalize) * vol);
                    got += 1;
                }
                None => *s = silence,
            }
        }
    }
    sh.played_frames.fetch_add((got / ch.max(1)) as u64, SeqCst);
    if got < data.len() && sh.decoding_done.swap(false, SeqCst) {
        sh.ended.store(true, SeqCst);
    }
}

// ───────────────────────────── decoding ─────────────────────────────

fn alive(sh: &Shared, gen: u64) -> bool {
    sh.generation.load(SeqCst) == gen
}

/// Push samples with ~2 s of back-pressure. Returns false if this track was superseded.
fn push(sh: &Shared, gen: u64, data: &[f32]) -> bool {
    let cap = sh.rate as usize * sh.channels * 2;
    loop {
        {
            let mut b = lock(&sh.buf);
            if !alive(sh, gen) {
                return false;
            }
            if b.len() < cap {
                b.extend(data.iter().copied());
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Linear resampler over interleaved frames.
struct Resampler {
    step: f64,
    pos: f64,
    prev: Vec<f32>,
    ch: usize,
}

impl Resampler {
    fn new(src_rate: u32, dst_rate: u32, ch: usize) -> Self {
        Self {
            step: src_rate as f64 / dst_rate as f64,
            pos: 0.0,
            prev: Vec::new(),
            ch,
        }
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let ch = self.ch;
        let n = input.len() / ch;
        if n == 0 {
            return;
        }
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        if self.prev.is_empty() {
            self.prev = input[..ch].to_vec();
        }
        // Virtual frame 0 = prev, frame k = input[k-1].
        while (self.pos as usize) < n {
            let i = self.pos as usize;
            let frac = (self.pos - i as f64) as f32;
            for c in 0..ch {
                let a = if i == 0 { self.prev[c] } else { input[(i - 1) * ch + c] };
                let b = input[i * ch + c];
                out.push(a + (b - a) * frac);
            }
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.prev = input[(n - 1) * ch..n * ch].to_vec();
    }
}

fn remap(input: &[f32], src: usize, dst: usize, out: &mut Vec<f32>) {
    if src == dst {
        out.extend_from_slice(input);
        return;
    }
    for frame in input.chunks_exact(src) {
        for c in 0..dst {
            let v = if src == 1 {
                frame[0]
            } else if dst == 1 {
                (frame[0] + frame[1]) * 0.5
            } else {
                frame[c.min(src - 1)]
            };
            out.push(v);
        }
    }
}

fn decode_job(sh: &Shared, url: &str, start: f64, gen: u64) -> Result<(), String> {
    let resp = ureq::get(url)
        .call()
        .map_err(|e| format!("request failed: {e}"))?;
    let ctype = resp.content_type().to_string();
    let mut bytes = Vec::new();
    resp.into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("download failed: {e}"))?;
    if !alive(sh, gen) {
        return Ok(());
    }

    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.mime_type(&ctype);
    hint.with_extension("m4a");
    let mut format = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("probe: {e}"))?
        .format;
    let track = format.default_track().ok_or("no audio track")?.clone();
    let track_id = track.id;
    let params = track.codec_params;
    if let (Some(n), Some(r)) = (params.n_frames, params.sample_rate) {
        sh.duration_ms.store((n as f64 / r as f64 * 1000.0) as u64, SeqCst);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|e| format!("decoder: {e}"))?;

    if start > 0.5 {
        let t = Time::new(start as u64, start.fract());
        let _ = format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: t,
                track_id: Some(track_id),
            },
        );
        decoder.reset();
    }

    let mut resampler: Option<Resampler> = None;
    let mut tmp: Vec<f32> = Vec::new();
    let mut out: Vec<f32> = Vec::new();

    loop {
        if !alive(sh, gen) {
            return Ok(());
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(format!("read: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let src_ch = spec.channels.count().max(1);
                let rs = resampler
                    .get_or_insert_with(|| Resampler::new(spec.rate, sh.rate, src_ch));
                let mut sb = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                sb.copy_interleaved_ref(decoded);
                tmp.clear();
                out.clear();
                rs.process(sb.samples(), &mut tmp);
                remap(&tmp, src_ch, sh.channels, &mut out);
                if !push(sh, gen, &out) {
                    return Ok(());
                }
            }
            Err(SymphoniaError::DecodeError(e)) => eprintln!("audio: decode error (skipped): {e}"),
            Err(e) => return Err(format!("decode: {e}")),
        }
    }

    let _guard = lock(&sh.buf);
    if alive(sh, gen) {
        sh.decoding_done.store(true, SeqCst);
    }
    Ok(())
}