use crate::core::queue::Queue;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub eq: [f32; 5],
    pub folders: Vec<String>,
    pub online_lyrics: bool,
    pub netease: bool,
    pub lyrica_url: String,
    pub karaoke: bool,
    pub gpu: bool,
    pub animations: bool,
    pub close_to_tray: bool,
    pub auto_update: bool,
    pub devbuilds: bool,
    pub skipped_version: String,
    pub accent_from_cover: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.85,
            eq: [0.0; 5],
            folders: Vec::new(),
            online_lyrics: true,
            netease: true,
            lyrica_url: String::new(),
            karaoke: false,
            gpu: false,
            animations: true,
            close_to_tray: true,
            auto_update: true,
            devbuilds: false,
            skipped_version: String::new(),
            accent_from_cover: true,
        }
    }
}

/// Lo que se recupera al volver a abrir la app.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub queue: Queue,
    pub position: f64,
    pub favorites: Vec<String>,
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Escritura atómica: un corte de luz no deja el archivo a medias.
pub fn save<T: Serialize>(path: &Path, value: &T) {
    let tmp = path.with_extension("tmp");
    if let Ok(json) = serde_json::to_vec(value) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}
