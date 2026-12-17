//! Audio en PC: Symphonia decodifica, rodio/cpal reproducen.

use super::{Player, State, BARS};
use crate::core::align;
use crate::core::queue::Queue;
use crate::library::Track;
use rodio::source::SeekError;
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};
use std::collections::HashMap;
use std::num::NonZero;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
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
        r.register_all::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

/// Decodificador que entrega muestras entrelazadas.
struct Stream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    buffer: Vec<f32>,
    at: usize,
    channels: u16,
    rate: u32,
    duration: Option<Duration>,
}

impl Stream {
    fn open(path: &Path) -> Option<Self> {
        let file = std::fs::File::open(path).ok()?;
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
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

    fn sample(&mut self) -> Option<f32> {
        if self.at >= self.buffer.len() {
            self.refill()?;
        }
        self.at += 1;
        Some(self.buffer[self.at - 1])
    }

    fn seek(&mut self, pos: Duration) {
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

#[derive(Default)]
struct Shared {
    gains: [AtomicU32; 5],
    gains_version: AtomicU32,
    levels: [AtomicU32; BARS],
}

const EQ_FREQS: [f32; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    fn peaking(freq: f32, gain_db: f32, rate: f32) -> Self {
        let amp = 10f32.powf(gain_db / 40.0);
        let w = std::f32::consts::TAU * freq.min(rate * 0.45) / rate;
        let alpha = w.sin() / 2.0;
        let a0 = 1.0 + alpha / amp;
        Biquad {
            b: [(1.0 + alpha * amp) / a0, -2.0 * w.cos() / a0, (1.0 - alpha * amp) / a0],
            a: [-2.0 * w.cos() / a0, (1.0 - alpha / amp) / a0],
            z: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

const WINDOW: usize = 1024;

/// Fuente de rodio: ecualiza y mide niveles mientras suena.
struct Voice {
    stream: Stream,
    shared: Arc<Shared>,
    filters: Vec<[Biquad; 5]>,
    gains_seen: u32,
    active: bool,
    preamp: f32,
    channel: usize,
    window: Vec<f32>,
}

impl Voice {
    fn new(stream: Stream, shared: Arc<Shared>) -> Self {
        let mut v = Voice {
            stream,
            shared,
            filters: Vec::new(),
            gains_seen: u32::MAX,
            active: false,
            preamp: 1.0,
            channel: 0,
            window: Vec::with_capacity(WINDOW),
        };
        v.configure();
        v
    }

    fn configure(&mut self) {
        self.gains_seen = self.shared.gains_version.load(Relaxed);
        let gains: [f32; 5] = std::array::from_fn(|i| f32::from_bits(self.shared.gains[i].load(Relaxed)));
        self.active = gains.iter().any(|g| g.abs() > 0.05);
        // Baja el volumen lo que sube la banda más alta para no saturar.
        self.preamp = 10f32.powf(-gains.iter().fold(0.0f32, |a, g| a.max(*g)) / 30.0);
        let rate = self.stream.rate as f32;
        let bank: [Biquad; 5] = std::array::from_fn(|i| Biquad::peaking(EQ_FREQS[i], gains[i], rate));
        self.filters = vec![bank; self.stream.channels.max(1) as usize];
    }

    /// Goertzel en 24 bandas logarítmicas: barato y suficiente para dibujar.
    fn measure(&mut self) {
        let rate = self.stream.rate as f32;
        for (i, out) in self.shared.levels.iter().enumerate() {
            let freq = 50.0 * (11_000.0f32 / 50.0).powf(i as f32 / (BARS - 1) as f32);
            let k = 2.0 * (std::f32::consts::TAU * freq / rate).cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &x in &self.window {
                let s0 = x + k * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let mag = (s1 * s1 + s2 * s2 - k * s1 * s2).max(0.0).sqrt() / (WINDOW as f32 / 2.0);
            let db = 20.0 * (mag + 1e-6).log10() + i as f32 * 0.7;
            out.store(((db + 48.0) / 40.0).clamp(0.0, 1.0).to_bits(), Relaxed);
        }
    }
}

impl Iterator for Voice {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let mut x = self.stream.sample()?;
        if self.channel == 0 {
            self.window.push(x);
            if self.window.len() == WINDOW {
                self.measure();
                self.window.clear();
            }
            if self.shared.gains_version.load(Relaxed) != self.gains_seen {
                self.configure();
            }
        }
        if self.active {
            x *= self.preamp;
            if let Some(bank) = self.filters.get_mut(self.channel) {
                for f in bank {
                    x = f.run(x);
                }
            }
            x = x.clamp(-1.0, 1.0);
        }
        self.channel = (self.channel + 1) % self.stream.channels.max(1) as usize;
        Some(x)
    }
}

impl Source for Voice {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        NonZero::new(self.stream.channels).unwrap_or(NonZero::<u16>::MIN)
    }
    fn sample_rate(&self) -> SampleRate {
        NonZero::new(self.stream.rate).unwrap_or(NonZero::<u32>::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        self.stream.duration
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.stream.seek(pos);
        self.channel = 0;
        self.window.clear();
        self.filters.iter_mut().flatten().for_each(|f| f.z = [0.0; 2]);
        Ok(())
    }
}

/// Energía de la banda vocal de todo el archivo, para cuadrar la letra.
/// Es lento: llamar desde un hilo aparte.
pub fn envelope(path: &Path) -> Vec<f32> {
    let Some(mut s) = Stream::open(path) else { return Vec::new() };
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

pub struct DesktopPlayer {
    sink: Option<MixerDeviceSink>,
    deck: Option<rodio::Player>,
    queue: Queue,
    tracks: HashMap<String, Track>,
    shared: Arc<Shared>,
    volume: f32,
    duration: f64,
    failures: usize,
}

impl DesktopPlayer {
    pub fn new(queue: Queue) -> Self {
        DesktopPlayer {
            sink: None,
            deck: None,
            queue,
            tracks: HashMap::new(),
            shared: Arc::default(),
            volume: 1.0,
            duration: 0.0,
            failures: 0,
        }
    }

    pub fn saved_queue(&self) -> Queue {
        self.queue.clone()
    }

    /// Abre la salida de audio solo cuando hace falta.
    fn output(&mut self) -> Option<&MixerDeviceSink> {
        if self.sink.is_none() {
            let mut sink = DeviceSinkBuilder::open_default_sink().ok()?;
            sink.log_on_drop(false);
            self.sink = Some(sink);
        }
        self.sink.as_ref()
    }

    fn load(&mut self, position: f64, play: bool) -> bool {
        self.deck = None;
        self.duration = 0.0;
        let Some(track) = self.queue.current().and_then(|id| self.tracks.get(id)).cloned() else { return false };
        let Some(stream) = Stream::open(Path::new(&track.id)) else { return false };
        self.duration = stream.duration.map(|d| d.as_secs_f64()).filter(|d| *d > 0.0).unwrap_or(track.duration);
        let voice = Voice::new(stream, self.shared.clone());
        let volume = self.volume;
        let Some(sink) = self.output() else { return false };
        let deck = rodio::Player::connect_new(sink.mixer());
        deck.set_volume(volume * volume);
        deck.pause();
        deck.append(voice);
        if position > 0.5 {
            // Se pide desde otro hilo: la respuesta la da el hilo de audio.
            deck.play();
            let _ = deck.try_seek(Duration::from_secs_f64(position));
            deck.pause();
        }
        if play {
            deck.play();
        }
        self.deck = Some(deck);
        self.failures = 0;
        true
    }

    /// Carga la canción actual, saltando las que no se puedan abrir.
    fn load_or_skip(&mut self, position: f64, play: bool) {
        while !self.load(position, play) {
            self.failures += 1;
            if self.failures >= self.queue.items().len().min(10) || self.queue.next(false).is_none() {
                self.failures = 0;
                break;
            }
        }
    }

    fn playing(&self) -> bool {
        self.deck.as_ref().is_some_and(|d| !d.is_paused() && !d.empty())
    }

    fn remember(&mut self, track: &Track) {
        self.tracks.insert(track.id.clone(), track.clone());
    }

    /// Actualiza el catálogo sin cortar lo que suena.
    pub fn update_tracks(&mut self, tracks: &[Track]) {
        self.tracks = tracks.iter().map(|t| (t.id.clone(), t.clone())).collect();
        let current = self.queue.current().map(str::to_owned);
        let known = &self.tracks;
        self.queue.retain(|id| known.contains_key(id));
        if current.is_some_and(|c| !known.contains_key(&c)) {
            self.deck = None;
        }
    }

    /// Vuelve a la canción guardada de la sesión anterior, en pausa.
    pub fn restore(&mut self, position: f64) {
        if self.queue.current().is_some_and(|id| self.tracks.contains_key(id)) {
            self.load(position, false);
        }
    }

    /// Hay que llamarlo a menudo: pasa a la siguiente al terminar.
    pub fn tick(&mut self) {
        if self.deck.as_ref().is_some_and(|d| d.empty()) {
            if self.queue.next(true).is_some() {
                self.load_or_skip(0.0, true);
            } else {
                self.load(0.0, false);
            }
        }
    }
}

impl Player for DesktopPlayer {
    fn set_queue(&mut self, tracks: &[Track], start: usize, position: f64, play: bool) {
        for t in tracks {
            self.remember(t);
        }
        self.queue.set(tracks.iter().map(|t| t.id.clone()).collect(), start);
        self.load_or_skip(position, play);
    }

    fn state(&mut self) -> State {
        State {
            id: self.queue.current().map(str::to_owned),
            position: self.deck.as_ref().map(|d| d.get_pos().as_secs_f64()).unwrap_or(0.0),
            duration: self.duration,
            playing: self.playing(),
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat,
        }
    }

    fn toggle(&mut self) {
        if self.playing() {
            self.pause()
        } else {
            self.play()
        }
    }

    fn play(&mut self) {
        match &self.deck {
            Some(d) => d.play(),
            None => self.load_or_skip(0.0, true),
        }
    }

    fn pause(&mut self) {
        if let Some(d) = &self.deck {
            d.pause();
        }
    }

    fn next(&mut self) {
        if self.queue.next(false).is_some() {
            self.load_or_skip(0.0, true);
        }
    }

    fn prev(&mut self) {
        let position = self.state().position;
        if position > 3.0 {
            self.seek(0.0);
        } else if self.queue.prev().is_some() {
            self.load_or_skip(0.0, true);
        }
    }

    fn seek(&mut self, secs: f64) {
        let secs = secs.clamp(0.0, (self.duration - 0.2).max(0.0));
        if let Some(d) = &self.deck {
            let paused = d.is_paused();
            // Con la salida en pausa el hilo de audio no atiende la petición.
            d.play();
            let _ = d.try_seek(Duration::from_secs_f64(secs));
            if paused {
                d.pause();
            }
        }
    }

    fn jump(&mut self, index: usize) {
        if self.queue.jump(index).is_some() {
            self.load_or_skip(0.0, true);
        }
    }

    fn set_shuffle(&mut self, on: bool) {
        self.queue.set_shuffle(on);
    }

    fn cycle_repeat(&mut self) {
        self.queue.repeat = self.queue.repeat.cycle();
    }

    fn play_next(&mut self, track: &Track) {
        self.remember(track);
        self.queue.play_next(track.id.clone());
    }

    fn enqueue(&mut self, track: &Track) {
        self.remember(track);
        self.queue.add(track.id.clone());
    }

    fn remove_at(&mut self, index: usize) {
        self.queue.remove(index);
    }

    fn queue(&mut self) -> (Vec<String>, usize) {
        (self.queue.items().to_vec(), self.queue.pos())
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(d) = &self.deck {
            d.set_volume(self.volume * self.volume);
        }
    }

    fn set_eq(&mut self, gains: [f32; 5]) {
        for (slot, g) in self.shared.gains.iter().zip(gains) {
            slot.store(g.clamp(-12.0, 12.0).to_bits(), Relaxed);
        }
        self.shared.gains_version.fetch_add(1, Relaxed);
    }

    fn levels(&mut self) -> [f32; BARS] {
        let playing = self.playing();
        std::array::from_fn(|i| if playing { f32::from_bits(self.shared.levels[i].load(Relaxed)) } else { 0.0 })
    }
}
