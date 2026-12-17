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
    /// Un archivo dañado puede hacer saltar un `panic` dentro del decodificador: aquí se
    /// convierte en "no se puede abrir" en vez de tumbar la app.
    pub fn open(file: File, extension: &str) -> Option<Self> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Self::open_inner(file, extension))).ok().flatten()
    }

    fn open_inner(file: File, extension: &str) -> Option<Self> {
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
        let rate = params.sample_rate.filter(|r| *r > 0).unwrap_or(44_100);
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
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.refill_inner())).ok().flatten()
    }

    fn refill_inner(&mut self) -> Option<()> {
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
        let seeked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.format.seek(SeekMode::Accurate, to)));
        if let Ok(Ok(done)) = seeked {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn wav(rate: u32, channels: u16, frames: u32) -> Vec<u8> {
        let data = frames * channels as u32 * 2;
        let mut v = Vec::new();
        v.extend(b"RIFF");
        v.extend((36 + data).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(channels.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend((rate * channels as u32 * 2).to_le_bytes());
        v.extend((channels * 2).to_le_bytes());
        v.extend(16u16.to_le_bytes());
        v.extend(b"data");
        v.extend(data.to_le_bytes());
        for i in 0..frames * channels as u32 {
            v.extend((((i % 100) as i16 - 50) * 300).to_le_bytes());
        }
        v
    }

    fn open(name: &str, bytes: &[u8], ext: &str) -> Option<Stream> {
        let path = std::env::temp_dir().join(format!("ikm-dec-{name}-{}.{ext}", std::process::id()));
        std::fs::File::create(&path).unwrap().write_all(bytes).unwrap();
        let out = Stream::open(File::open(&path).unwrap(), ext);
        let _ = std::fs::remove_file(&path);
        out
    }

    #[test]
    fn decodes_a_wav_and_seeks() {
        let mut s = open("ok", &wav(8000, 2, 16_000), "wav").expect("wav válido");
        assert_eq!((s.channels, s.rate), (2, 8000));
        assert_eq!(s.duration.map(|d| d.as_secs()), Some(2));
        let mut n = 0;
        while s.sample().is_some() {
            n += 1;
        }
        assert_eq!(n, 32_000);
        s.seek(Duration::from_millis(500));
        assert!(s.sample().is_some());
        s.seek(Duration::from_secs(9999)); // más allá del final: no debe fallar
        let _ = s.sample();
    }

    #[test]
    fn broken_files_do_not_panic() {
        let good = wav(8000, 1, 4000);
        for (i, cut) in [0usize, 4, 20, 44, 100, good.len() - 1].into_iter().enumerate() {
            let _ = open(&format!("cut{i}"), &good[..cut], "wav");
        }
        let _ = open("rate0", &wav(0, 2, 100), "wav");
        let _ = open("junk", &[0xAB; 5000], "mp3");
        let _ = open("junk2", &[0u8; 5000], "flac");
        let mut flipped = good.clone();
        for k in (12..flipped.len()).step_by(7) {
            flipped[k] ^= 0xFF;
        }
        let _ = open("flip", &flipped, "wav");
    }
}
