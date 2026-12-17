//! Decodificación con Symphonia (compartida por PC y Android).

use crate::core::align;
use std::fs::File;
use std::sync::OnceLock;
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecRegistry, Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

fn codecs() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        #[cfg(not(target_os = "android"))]
        r.register_all::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

/// Decodificador que entrega muestras entrelazadas.
pub struct Stream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    buffer: Vec<f32>,
    at: usize,
    pub channels: u16,
    pub rate: u32,
    pub duration: Option<Duration>,
}

impl Stream {
    pub fn open(file: File, extension: &str) -> Option<Self> {
        let mut hint = Hint::new();
        if !extension.is_empty() {
            hint.with_extension(extension);
        }
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let format_opts = FormatOptions { enable_gapless: true, ..Default::default() };
        let format = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &MetadataOptions::default())
            .ok()?
            .format;
        let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL)?;
        let params = track.codec_params.clone();
        let track = track.id;
        let decoder = codecs().make(&params, &DecoderOptions::default()).ok()?;
        let rate = params.sample_rate.unwrap_or(44_100);
        let duration = params.n_frames.map(|n| Duration::from_secs_f64(n as f64 / rate as f64));
        let mut s = Stream {
            format,
            decoder,
            track,
            buffer: Vec::new(),
            at: 0,
            channels: params.channels.map(|c| c.count() as u16).unwrap_or(2),
            rate,
            duration,
        };
        s.refill()?; // El primer paquete fija canales y frecuencia reales.
        Some(s)
    }

    fn refill(&mut self) -> Option<()> {
        let mut errors = 0;
        loop {
            let packet = self.format.next_packet().ok()?;
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(audio) => {
                    let spec = *audio.spec();
                    let mut samples = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
                    samples.copy_interleaved_ref(audio);
                    if samples.samples().is_empty() {
                        continue;
                    }
                    self.channels = spec.channels.count() as u16;
                    self.rate = spec.rate;
                    self.buffer.clear();
                    self.buffer.extend_from_slice(samples.samples());
                    self.at = 0;
                    return Some(());
                }
                Err(SymError::DecodeError(_)) if errors < 50 => errors += 1,
                Err(_) => return None,
            }
        }
    }

    pub fn sample(&mut self) -> Option<f32> {
        if self.at >= self.buffer.len() {
            self.refill()?;
        }
        self.at += 1;
        Some(self.buffer[self.at - 1])
    }

    pub fn seek(&mut self, pos: Duration) {
        let time = Time::from(pos.as_secs_f64());
        let to = SeekTo::Time { time, track_id: Some(self.track) };
        if let Ok(done) = self.format.seek(SeekMode::Accurate, to) {
            self.decoder.reset();
            self.buffer.clear();
            self.at = 0;
            // El formato puede quedarse algo antes de lo pedido: se descarta.
            let skip = done.required_ts.saturating_sub(done.actual_ts);
            for _ in 0..skip.min(self.rate as u64 * 5) * self.channels as u64 {
                if self.sample().is_none() {
                    break;
                }
            }
        }
    }
}

/// Energía de la banda vocal de todo el archivo, para cuadrar la letra.
/// Es lento: llamar desde un hilo aparte.
pub fn envelope(file: File, extension: &str) -> Vec<f32> {
    let Some(mut s) = Stream::open(file, extension) else { return Vec::new() };
    let channels = s.channels.max(1) as usize;
    let step = (s.rate as f64 / align::RATE) as usize;
    let rate = s.rate as f32;
    let hp = 1.0 - (std::f32::consts::TAU * 300.0 / rate);
    let lp = (std::f32::consts::TAU * 3000.0 / rate).min(1.0);
    let (mut prev, mut high, mut low, mut sum, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0usize);
    let mut out = Vec::new();
    'all: while out.len() < (align::RATE * 900.0) as usize {
        let mut mono = 0.0;
        for _ in 0..channels {
            match s.sample() {
                Some(x) => mono += x,
                None => break 'all,
            }
        }
        mono /= channels as f32;
        high = hp * (high + mono - prev);
        prev = mono;
        low += lp * (high - low);
        sum += low * low;
        n += 1;
        if n >= step {
            out.push((sum / n as f32).sqrt());
            (sum, n) = (0.0, 0);
        }
    }
    out
}
