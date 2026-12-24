//! Audio en PC: Symphonia decodifica, rodio/cpal reproducen.

use super::{Player, State, BARS};
use crate::decode::Stream;
use crate::core::queue::Queue;
use crate::library::Track;
use rodio::source::SeekError;
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};
use std::collections::HashMap;
use std::num::NonZero;
use std::path::Path;
use rodio::cpal::ErrorKind;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[derive(Default)]
struct Shared {
    gains: [AtomicU32; 5],
    gains_version: AtomicU32,
    /// Velocidad de reproducción (bits de un f32; 1.0 = normal).
    speed: AtomicU32,
    levels: [AtomicU32; BARS],
    /// La salida de audio ha dejado de funcionar y hay que abrir otra.
    lost: AtomicBool,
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
    // Cambio de velocidad: se interpola entre dos fotogramas (un sample por canal) seguidos.
    frame_a: Vec<f32>,
    frame_b: Vec<f32>,
    has_b: bool,
    primed: bool,
    ended: bool,
    out_ch: usize,
    t: f64,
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
            frame_a: Vec::new(),
            frame_b: Vec::new(),
            has_b: false,
            primed: false,
            ended: false,
            out_ch: 0,
            t: 0.0,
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

impl Voice {
    fn read_frame(&mut self, out: &mut Vec<f32>) -> bool {
        out.clear();
        for _ in 0..self.stream.channels.max(1) {
            match self.raw_next() {
                Some(x) => out.push(x),
                None => return false,
            }
        }
        true
    }

    /// Siguiente sample ya ecualizado, sin cambio de velocidad.
    fn raw_next(&mut self) -> Option<f32> {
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

impl Iterator for Voice {
    type Item = f32;

    /// Velocidad como en un tocadiscos: se salta (o repite) parte de los fotogramas interpolando, así que
    /// también cambia el tono. A 1× sale exactamente lo que se decodifica.
    fn next(&mut self) -> Option<f32> {
        if self.ended {
            return None;
        }
        let ch = self.stream.channels.max(1) as usize;
        if !self.primed {
            let mut a = std::mem::take(&mut self.frame_a);
            let ok = self.read_frame(&mut a);
            self.frame_a = a;
            if !ok {
                self.ended = true;
                return None;
            }
            let mut b = std::mem::take(&mut self.frame_b);
            self.has_b = self.read_frame(&mut b);
            self.frame_b = b;
            self.t = 0.0;
            self.out_ch = 0;
            self.primed = true;
        }
        let c = self.out_ch;
        let t = self.t as f32;
        let x = if t == 0.0 || !self.has_b { self.frame_a[c] } else { self.frame_a[c] * (1.0 - t) + self.frame_b[c] * t };
        self.out_ch += 1;
        if self.out_ch == ch {
            self.out_ch = 0;
            let speed = f32::from_bits(self.shared.speed.load(Relaxed));
            self.t += if speed.is_finite() { speed.clamp(0.5, 2.0) as f64 } else { 1.0 };
            while self.t >= 1.0 {
                self.t -= 1.0;
                if !self.has_b {
                    self.ended = true;
                    break;
                }
                std::mem::swap(&mut self.frame_a, &mut self.frame_b);
                let mut b = std::mem::take(&mut self.frame_b);
                self.has_b = self.read_frame(&mut b);
                self.frame_b = b;
            }
        }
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
        self.primed = false;
        self.ended = false;
        self.window.clear();
        self.filters.iter_mut().flatten().for_each(|f| f.z = [0.0; 2]);
        Ok(())
    }
}

pub struct DesktopPlayer {
    sink: Option<MixerDeviceSink>,
    deck: Option<rodio::Player>,
    queue: Queue,
    tracks: HashMap<String, Track>,
    shared: Arc<Shared>,
    volume: f32,
    speed: f32,
    stop_after: bool,
    /// (posición en la canción, posición que decía rodio) en el último cambio de velocidad, salto o carga.
    anchor: (f64, f64),
    duration: f64,
    failures: usize,
    /// Posición y si sonaba cuando se perdió la salida; y último intento.
    recover: Option<(f64, bool, Instant)>,
    /// Última posición vista y desde cuándo no cambia.
    moving: (f64, Instant),
}

impl DesktopPlayer {
    pub fn new(queue: Queue) -> Self {
        let shared = Shared::default();
        shared.speed.store(1.0f32.to_bits(), Relaxed);
        DesktopPlayer {
            sink: None,
            deck: None,
            queue,
            tracks: HashMap::new(),
            shared: Arc::new(shared),
            volume: 1.0,
            speed: 1.0,
            stop_after: false,
            anchor: (0.0, 0.0),
            duration: 0.0,
            failures: 0,
            recover: None,
            moving: (0.0, Instant::now()),
        }
    }

    pub fn saved_queue(&self) -> Queue {
        self.queue.clone()
    }

    /// Abre la salida de audio solo cuando hace falta.
    fn output(&mut self) -> Option<&MixerDeviceSink> {
        if self.sink.is_none() {
            let shared = self.shared.clone();
            let on_error = move |e: rodio::cpal::Error| {
                if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable) {
                    shared.lost.store(true, Relaxed);
                }
            };
            let mut sink = DeviceSinkBuilder::from_default_device()
                .and_then(|b| b.with_error_callback(on_error).open_sink_or_fallback())
                .or_else(|_| DeviceSinkBuilder::open_default_sink())
                .ok()?;
            sink.log_on_drop(false);
            self.sink = Some(sink);
        }
        self.sink.as_ref()
    }

    fn load(&mut self, position: f64, play: bool) -> bool {
        self.deck = None;
        self.duration = 0.0;
        let Some(track) = self.queue.current().and_then(|id| self.tracks.get(id)).cloned() else { return false };
        let path = Path::new(&track.id);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Some(stream) = std::fs::File::open(path).ok().and_then(|f| Stream::open(f, ext)) else { return false };
        self.duration = stream.duration.map(|d| d.as_secs_f64()).filter(|d| *d > 0.0).unwrap_or(track.duration);
        let voice = Voice::new(stream, self.shared.clone());
        let volume = self.volume;
        let Some(sink) = self.output() else { return false };
        let deck = rodio::Player::connect_new(sink.mixer());
        deck.set_volume(volume * volume);
        deck.pause();
        deck.append(voice);
        self.anchor = (0.0, 0.0);
        if position > 0.5 {
            // Se pide desde otro hilo: la respuesta la da el hilo de audio.
            deck.play();
            let _ = deck.try_seek(Duration::from_secs_f64(position));
            deck.pause();
            self.anchor = (position, position);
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
        self.recover = None;
        while !self.load(position, play) {
            self.failures += 1;
            if self.failures >= self.queue.items().len().min(10) || self.queue.next(false).is_none() {
                self.failures = 0;
                break;
            }
        }
    }

    /// Pausa al acabar la canción actual (temporizador «Al acabar»).
    pub fn stop_after_track(&mut self, on: bool) {
        self.stop_after = on;
    }

    /// Posición dentro de la canción. rodio cuenta tiempo de salida, que a otra velocidad no es el de la canción.
    fn src_pos(&self) -> f64 {
        let Some(d) = &self.deck else { return 0.0 };
        (self.anchor.0 + (d.get_pos().as_secs_f64() - self.anchor.1) * self.speed as f64).max(0.0)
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
        // Hay fallos que el sistema no avisa: la posición se queda quieta.
        let position = self.deck.as_ref().map(|d| d.get_pos().as_secs_f64()).unwrap_or(0.0);
        if !self.playing() || position != self.moving.0 {
            self.moving = (position, Instant::now());
        }
        let stuck = self.moving.1.elapsed() >= Duration::from_secs(3);
        if (self.shared.lost.swap(false, Relaxed) || stuck) && self.recover.is_none() {
            self.moving.1 = Instant::now();
            if self.deck.is_some() {
                self.recover = Some((self.src_pos(), self.playing(), Instant::now()));
            }
            self.deck = None;
            self.sink = None;
        }
        // Auriculares desconectados, cambio de salida...: se vuelve a abrir.
        if let Some((position, play, since)) = self.recover {
            if since.elapsed() >= Duration::from_secs(1) {
                self.sink = None;
                self.recover = if self.load(position, play) { None } else { Some((position, play, Instant::now())) };
            }
            return;
        }
        if self.deck.as_ref().is_some_and(|d| d.empty()) {
            let play = !std::mem::take(&mut self.stop_after);
            if self.queue.next(true).is_some() {
                self.load_or_skip(0.0, play);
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
            position: self.src_pos(),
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
            self.anchor = (secs, secs);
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

    fn set_speed(&mut self, speed: f32) {
        // La posición se fija con la velocidad vieja antes de cambiar.
        let here = self.src_pos();
        self.speed = if speed.is_finite() { speed.clamp(0.5, 2.0) } else { 1.0 };
        self.shared.speed.store(self.speed.to_bits(), Relaxed);
        if let Some(d) = &self.deck {
            self.anchor = (here, d.get_pos().as_secs_f64());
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Amplitud de salida (pico, ya estabilizada) de un seno puro.
    fn gain_at(filter: Biquad, tone: f32, rate: f32) -> f32 {
        let mut f = filter;
        let mut peak = 0.0f32;
        for n in 0..(rate as usize * 2) {
            let y = f.run((std::f32::consts::TAU * tone * n as f32 / rate).sin());
            if n > rate as usize {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn peaking_band_boosts_only_its_frequency() {
        let rate = 44_100.0;
        let boost = Biquad::peaking(910.0, 12.0, rate);
        let at = gain_at(boost, 910.0, rate);
        assert!((at - 3.98).abs() < 0.2, "+12 dB en su banda: {at}");
        assert!((gain_at(boost, 60.0, rate) - 1.0).abs() < 0.1);
        assert!((gain_at(boost, 14_000.0, rate) - 1.0).abs() < 0.1);
        let cut = Biquad::peaking(910.0, -12.0, rate);
        assert!((gain_at(cut, 910.0, rate) - 0.25).abs() < 0.05);
    }

    #[test]
    fn flat_bands_are_transparent_and_stable_at_any_rate() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for freq in EQ_FREQS {
                assert!((gain_at(Biquad::peaking(freq, 0.0, rate), 1_000.0, rate) - 1.0).abs() < 0.01);
                // Con la ganancia máxima nunca se dispara.
                assert!(gain_at(Biquad::peaking(freq, 12.0, rate), freq.min(rate * 0.4), rate) < 6.0);
            }
        }
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    /// WAV de 16 bits y 2 canales con `frames` fotogramas: el canal izquierdo sube de 0 a casi 1.
    fn wav(frames: usize) -> std::path::PathBuf {
        let mut data = Vec::new();
        for i in 0..frames {
            let v = ((i as f32 / frames as f32) * 30000.0) as i16;
            data.extend_from_slice(&v.to_le_bytes());
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut f = Vec::new();
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        f.extend_from_slice(&16u32.to_le_bytes());
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&2u16.to_le_bytes());
        f.extend_from_slice(&8000u32.to_le_bytes());
        f.extend_from_slice(&32000u32.to_le_bytes());
        f.extend_from_slice(&4u16.to_le_bytes());
        f.extend_from_slice(&16u16.to_le_bytes());
        f.extend_from_slice(b"data");
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&data);
        let path = std::env::temp_dir().join(format!("ikm-speed-{}-{frames}.wav", std::process::id()));
        std::fs::write(&path, f).unwrap();
        path
    }

    fn voice(path: &Path, speed: f32) -> Voice {
        let shared = Shared::default();
        shared.speed.store(speed.to_bits(), Relaxed);
        let stream = Stream::open(std::fs::File::open(path).unwrap(), "wav").expect("wav");
        Voice::new(stream, Arc::new(shared))
    }

    #[test]
    fn la_velocidad_cambia_cuanto_dura_y_a_1x_no_toca_nada() {
        let path = wav(8000);
        let normal: Vec<f32> = voice(&path, 1.0).collect();
        let doble: Vec<f32> = voice(&path, 2.0).collect();
        let lenta: Vec<f32> = voice(&path, 0.5).collect();
        let _ = std::fs::remove_file(&path);
        assert_eq!(normal.len(), 16000);
        assert!((doble.len() as i64 - 8000).abs() <= 4, "2x: {}", doble.len());
        assert!((lenta.len() as i64 - 32000).abs() <= 4, "0.5x: {}", lenta.len());
        // La rampa sigue subiendo, sin saltos raros, a cualquier velocidad.
        for v in [&normal, &doble, &lenta] {
            let left: Vec<f32> = v.iter().step_by(2).copied().collect();
            assert!(left.windows(2).all(|w| w[1] >= w[0] - 1e-4));
        }
    }
}
