//! Mando a distancia del servicio de Media3.

use super::{Player, State, BARS};
use crate::core::queue::{Queue, Repeat};
use crate::library::Track;
use crate::platform::call;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Remote {
    id: Option<String>,
    position: f64,
    duration: f64,
    playing: bool,
    shuffle: bool,
    repeat: u8,
    queue: Vec<String>,
    index: usize,
}

pub struct AndroidPlayer {
    last: Remote,
    /// Cola de la sesión anterior, para recuperarla si el servicio está vacío.
    saved: Queue,
}

fn item(t: &Track) -> Value {
    json!({ "id": t.id, "title": t.title, "artist": t.artist, "album": t.album })
}

impl AndroidPlayer {
    pub fn new(saved: Queue) -> Self {
        AndroidPlayer { last: Remote::default(), saved }
    }

    pub fn saved_queue(&self) -> Queue {
        if self.last.queue.is_empty() {
            return self.saved.clone();
        }
        let mut q = Queue::default();
        q.set(self.last.queue.clone(), self.last.index);
        q
    }

    pub fn update_tracks(&mut self, _tracks: &[Track]) {}

    pub fn restore(&mut self, _position: f64) {}

    /// Recupera la cola guardada sin pisar lo que ya esté sonando.
    pub fn restore_queue(&mut self, tracks: &[&Track], index: usize, position: f64) {
        let list: Vec<Value> = tracks.iter().map(|t| item(t)).collect();
        call("restore", &json!({ "tracks": list, "start": index, "position": position, "play": false }).to_string());
    }

    pub fn saved_ids(&self) -> (Vec<String>, usize) {
        (self.saved.items().to_vec(), self.saved.pos())
    }
}

impl Player for AndroidPlayer {
    fn set_queue(&mut self, tracks: &[Track], start: usize, position: f64, play: bool) {
        let list: Vec<Value> = tracks.iter().map(item).collect();
        call("setQueue", &json!({ "tracks": list, "start": start, "position": position, "play": play }).to_string());
    }

    fn state(&mut self) -> State {
        if let Ok(r) = serde_json::from_str(&call("state", "")) {
            self.last = r;
        }
        State {
            id: self.last.id.clone(),
            position: self.last.position,
            duration: self.last.duration,
            playing: self.last.playing,
            shuffle: self.last.shuffle,
            // Constantes de Media3: 0 no, 1 una, 2 todas.
            repeat: match self.last.repeat {
                1 => Repeat::One,
                2 => Repeat::All,
                _ => Repeat::Off,
            },
        }
    }

    fn toggle(&mut self) {
        call("toggle", "");
    }
    fn play(&mut self) {
        call("play", "");
    }
    fn pause(&mut self) {
        call("pause", "");
    }
    fn next(&mut self) {
        call("next", "");
    }
    fn prev(&mut self) {
        call("prev", "");
    }
    fn seek(&mut self, secs: f64) {
        call("seek", &secs.to_string());
    }
    fn jump(&mut self, index: usize) {
        call("jump", &index.to_string());
    }
    fn set_shuffle(&mut self, on: bool) {
        call("shuffle", &on.to_string());
    }
    fn cycle_repeat(&mut self) {
        call("repeat", "");
    }
    fn play_next(&mut self, track: &Track) {
        call("playNext", &item(track).to_string());
    }
    fn enqueue(&mut self, track: &Track) {
        call("enqueue", &item(track).to_string());
    }
    fn remove_at(&mut self, index: usize) {
        call("remove", &index.to_string());
    }
    fn queue(&mut self) -> (Vec<String>, usize) {
        (self.last.queue.clone(), self.last.index)
    }
    fn set_volume(&mut self, _volume: f32) {}
    fn set_speed(&mut self, speed: f32) {
        call("speed", &speed.to_string());
    }
    fn set_eq(&mut self, gains: [f32; 5]) {
        call("eq", &json!(gains).to_string());
    }
    fn set_skip_silence(&mut self, on: bool) {
        call("skipsilence", if on { "1" } else { "0" });
    }
    fn levels(&mut self) -> [f32; BARS] {
        [0.0; BARS]
    }
}
