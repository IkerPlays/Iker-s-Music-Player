//! Interfaz común del reproductor. En PC el audio y la cola viven en Rust;
//! en Android los lleva un servicio de Media3 para que suene en segundo plano.

use crate::core::queue::Repeat;
use crate::library::Track;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(not(target_os = "android"))]
pub mod desktop;

pub const BARS: usize = 24;

#[derive(Clone, Debug, Default)]
pub struct State {
    pub id: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
}

pub trait Player {
    /// Carga una lista y coloca la reproducción en `start`.
    fn set_queue(&mut self, tracks: &[Track], start: usize, position: f64, play: bool);
    fn state(&mut self) -> State;
    fn toggle(&mut self);
    fn play(&mut self);
    fn pause(&mut self);
    fn next(&mut self);
    fn prev(&mut self);
    fn seek(&mut self, secs: f64);
    fn jump(&mut self, index: usize);
    fn set_shuffle(&mut self, on: bool);
    fn cycle_repeat(&mut self);
    fn play_next(&mut self, track: &Track);
    fn enqueue(&mut self, track: &Track);
    fn remove_at(&mut self, index: usize);
    /// Identificadores en orden de reproducción y posición actual.
    fn queue(&mut self) -> (Vec<String>, usize);
    fn set_volume(&mut self, volume: f32);
    fn set_eq(&mut self, gains: [f32; 5]);
    /// Velocidad de reproducción (1.0 = normal).
    fn set_speed(&mut self, speed: f32);
    /// Saltar los silencios (solo Android; en PC no hace nada).
    fn set_skip_silence(&mut self, _on: bool) {}
    /// Niveles 0..1 para el visualizador.
    fn levels(&mut self) -> [f32; BARS];
}
