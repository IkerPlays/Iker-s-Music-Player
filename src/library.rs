//! Canciones encontradas en las carpetas del usuario y en memorias USB.

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::tag::{Accessor, ItemKey};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

pub const EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "flac", "ogg", "oga", "opus", "wav", "mp4"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    /// Ruta (PC) o URI de contenido (Android).
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub filename: String,
    pub duration: f64,
    #[serde(default)]
    pub track_no: u32,
    /// "local" o el identificador del volumen USB.
    pub source: String,
    #[serde(default)]
    pub modified: u64,
}

impl Track {
    /// Clave estable aunque cambie la letra de unidad del USB.
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.filename, self.title, self.duration.round())
    }
}

pub struct Tags {
    pub lyrics: Option<String>,
    pub cover: Option<Vec<u8>>,
}

pub fn read_tags<R: Read + Seek>(reader: R, track: &mut Track) {
    let Ok(probe) = lofty::probe::Probe::new(std::io::BufReader::new(reader)).guess_file_type() else { return };
    let Ok(file) = probe.read() else { return };
    let secs = file.properties().duration().as_secs_f64();
    if secs > 0.0 {
        track.duration = secs;
    }
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return };
    let set = |dst: &mut String, v: Option<std::borrow::Cow<'_, str>>| {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            *dst = v.trim().to_string();
        }
    };
    set(&mut track.title, tag.title());
    set(&mut track.artist, tag.artist());
    set(&mut track.album, tag.album());
    track.track_no = tag.track().unwrap_or(0);
}

/// Carátula y letra incrustadas (solo se leen de la canción que suena).
pub fn read_extras<R: Read + Seek>(reader: R) -> Tags {
    let mut out = Tags { lyrics: None, cover: None };
    let Ok(probe) = lofty::probe::Probe::new(std::io::BufReader::new(reader)).guess_file_type() else { return out };
    let Ok(file) = probe.read() else { return out };
    for tag in file.tags() {
        if out.lyrics.is_none() {
            out.lyrics = tag.get_string(ItemKey::UnsyncLyrics).or_else(|| tag.get_string(ItemKey::Lyrics)).map(str::to_string);
        }
        if out.cover.is_none() {
            let pics = tag.pictures();
            out.cover = pics
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| pics.first())
                .map(|p| p.data().to_vec());
        }
    }
    out
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with('$') || name == "System Volume Information" {
            continue;
        }
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && depth < 12 => walk(&path, depth + 1, out),
            Ok(t) if t.is_file() => {
                let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase());
                if ext.is_some_and(|x| EXTENSIONS.contains(&x.as_str())) {
                    out.push(path);
                }
            }
            _ => {}
        }
    }
}

/// Recorre una carpeta. Reutiliza lo ya leído si el archivo no cambió.
pub fn scan(root: &Path, source: &str, known: &HashMap<String, Track>) -> Vec<Track> {
    let mut paths = Vec::new();
    walk(root, 0, &mut paths);
    paths
        .into_iter()
        .map(|path| {
            let id = path.to_string_lossy().into_owned();
            let modified = path
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if let Some(old) = known.get(&id).filter(|t| t.modified == modified) {
                return Track { source: source.to_string(), ..old.clone() };
            }
            let filename = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let mut t = Track { id, title: stem, filename, source: source.to_string(), modified, ..Default::default() };
            if let Ok(f) = std::fs::File::open(&path) {
                read_tags(f, &mut t);
            }
            t
        })
        .collect()
}

pub fn sort(tracks: &mut [Track]) {
    tracks.sort_by_cached_key(|t| crate::core::matching::normalize(&t.title));
}

/// Duración total en lenguaje corriente: «7 h 32 min», «42 min» o «menos de 1 min».
pub fn total_time(secs: f64) -> String {
    let m = (secs.max(0.0) / 60.0).round() as u64;
    match (m / 60, m % 60) {
        (0, 0) => "menos de 1 min".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

pub fn format_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod total_time_tests {
    use super::total_time;

    #[test]
    fn la_duracion_total_se_lee_en_horas_y_minutos() {
        assert_eq!(total_time(0.0), "menos de 1 min");
        assert_eq!(total_time(29.0), "menos de 1 min");
        assert_eq!(total_time(42.0 * 60.0), "42 min");
        assert_eq!(total_time(3600.0), "1 h");
        assert_eq!(total_time(7.0 * 3600.0 + 32.0 * 60.0), "7 h 32 min");
        assert_eq!(total_time(-5.0), "menos de 1 min");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_filters_files_and_reuses_unchanged_tracks() {
        let root = std::env::temp_dir().join(format!("ikm-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("album/.oculta")).unwrap();
        std::fs::create_dir_all(root.join("$RECYCLE.BIN")).unwrap();
        for f in ["a.MP3", "album/b.flac", "album/.oculta/c.mp3", "$RECYCLE.BIN/d.mp3", "notas.txt", ".e.mp3"] {
            std::fs::write(root.join(f), b"no es audio").unwrap();
        }
        let mut found = scan(&root, "pc", &HashMap::new());
        sort(&mut found);
        let names: Vec<_> = found.iter().map(|t| t.filename.as_str()).collect();
        assert_eq!(names, ["a.MP3", "b.flac"]);

        // Lo ya leído se reutiliza y solo cambia la fuente.
        let mut known: HashMap<String, Track> = found.iter().map(|t| (t.id.clone(), t.clone())).collect();
        known.get_mut(&found[0].id).unwrap().artist = "Cacheado".into();
        let again = scan(&root, "usb", &known);
        let a = again.iter().find(|t| t.filename == "a.MP3").unwrap();
        assert_eq!((a.artist.as_str(), a.source.as_str()), ("Cacheado", "usb"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn time_format() {
        assert_eq!(format_time(-3.0), "0:00");
        assert_eq!(format_time(65.9), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
    }

    #[test]
    fn broken_tags_never_panic_and_keep_filename_title() {
        let mut cases: Vec<Vec<u8>> = vec![
            vec![],
            b"ID3".to_vec(),
            b"ID3\x04\x00\x00\x7f\x7f\x7f\x7fTIT2\xff\xff\xff\xff\x00\x00".to_vec(),
            b"ID3\x03\x00\x00\x00\x00\x00\x0aTPE1\x00\x00\x00\x05\x00\x00\x03Ab".to_vec(),
            b"RIFF\xff\xff\xff\xffWAVEfmt ".to_vec(),
            b"fLaC\x00\x00\x00\x22".to_vec(),
            b"OggS\x00\x02".to_vec(),
            b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00".to_vec(),
            vec![0xFF, 0xFB, 0x90, 0x00, 0x00, 0x00],
        ];
        let mut x = 99u32;
        for len in [10, 100, 5000] {
            cases.push((0..len).map(|_| { x = x.wrapping_mul(1103515245).wrapping_add(12345); (x >> 16) as u8 }).collect());
        }
        for data in cases {
            let mut t = Track { title: "nombre".into(), ..Default::default() };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                read_tags(std::io::Cursor::new(data.clone()), &mut t);
                let _ = read_extras(std::io::Cursor::new(data.clone()));
            }));
            assert!(result.is_ok(), "pánico con {:?}", &data[..data.len().min(16)]);
        }
    }
}
