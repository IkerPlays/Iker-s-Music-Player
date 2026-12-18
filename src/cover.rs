//! Carátulas que el archivo no trae: se buscan en iTunes (sin clave) y se guardan en disco.

use crate::core::matching;
use crate::library::Track;
use crate::lyrics::providers;
use std::path::{Path, PathBuf};

/// Un "no encontrada" se recuerda una semana, para no repetir la búsqueda en cada reproducción.
const MISS_DAYS: u64 = 7;

fn files(dir: &Path, t: &Track) -> (PathBuf, PathBuf) {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(t.key().as_bytes());
    let name: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
    (dir.join(format!("{name}.jpg")), dir.join(format!("{name}.no")))
}

fn age_days(path: &Path) -> Option<u64> {
    let modified = path.metadata().ok()?.modified().ok()?;
    Some(modified.elapsed().ok()?.as_secs() / 86_400)
}

/// Tope de la carpeta de carátulas guardadas: al pasarlo se borran las más antiguas.
const MAX_BYTES: u64 = 120 * 1024 * 1024;

/// Mantiene la carpeta de carátulas por debajo del tope (borra primero lo más antiguo).
pub fn prune(data: &Path) {
    let Ok(entries) = std::fs::read_dir(data.join("caratulas")) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= MAX_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

/// Carátula de la canción: del disco si ya se buscó, y si no, de iTunes. Es lento: usar en un hilo aparte.
pub fn find(data: &Path, t: &Track) -> Option<Vec<u8>> {
    search(data, t, matching::queries(&t.title, &t.artist, &t.filename), "no")
}

/// Igual, pero con el artista y el título que identificó la letra (más fiables que el nombre del archivo).
pub fn find_as(data: &Path, t: &Track, title: &str, artist: &str) -> Option<Vec<u8>> {
    let known = matching::Query { title: title.to_string(), artist: artist.to_string() };
    search(data, t, vec![known], "nx")
}

/// `miss`: extensión del marcador de "no encontrada" (cada tipo de búsqueda tiene el suyo).
fn search(data: &Path, t: &Track, queries: Vec<matching::Query>, miss_ext: &str) -> Option<Vec<u8>> {
    let dir = data.join("caratulas");
    let _ = std::fs::create_dir_all(&dir);
    let (hit, _) = files(&dir, t);
    let miss = hit.with_extension(miss_ext);
    if let Ok(bytes) = std::fs::read(&hit) {
        return Some(bytes);
    }
    if age_days(&miss).is_some_and(|d| d < MISS_DAYS) {
        return None;
    }
    let mut answered = false;
    for q in queries.iter().filter(|q| !q.title.is_empty()).take(3) {
        let Ok(list) = providers::itunes_covers(format!("{} {}", q.artist, q.title).trim()) else { continue };
        answered = true;
        let best = list
            .into_iter()
            .filter_map(|(o, url)| {
                let length = matching::classify(t.duration, o.duration);
                // Un título suelto y genérico ("Random") solo vale si dura lo mismo que el archivo.
                if q.artist.is_empty() && !matches!(length, matching::Length::Exact | matching::Length::Close) {
                    return None;
                }
                Some((matching::score(q, &o.title, &o.artist, length), url))
            })
            .filter(|(score, _)| *score >= matching::ACCEPT)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, url)) = best {
            if let Ok(bytes) = crate::http::get_bytes(&url, 3 * 1024 * 1024) {
                if crate::art::make(&bytes).is_some() {
                    let _ = std::fs::write(&hit, &bytes);
                    return Some(bytes);
                }
            }
        }
    }
    if answered {
        let _ = std::fs::write(&miss, b"");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        Track { id: "/m/a.mp3".into(), title: "Zero to Hero".into(), artist: "BENEE".into(), filename: "a.mp3".into(), duration: 143.0, ..Default::default() }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ikm-cover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("caratulas")).unwrap();
        d
    }

    #[test]
    fn a_saved_cover_is_used_without_asking_the_network() {
        let data = temp("hit");
        let (hit, _) = files(&data.join("caratulas"), &track());
        std::fs::write(&hit, b"jpg").unwrap();
        assert_eq!(find(&data, &track()), Some(b"jpg".to_vec()));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn pruning_keeps_small_folders_untouched() {
        let data = temp("prune");
        let (hit, _) = files(&data.join("caratulas"), &track());
        std::fs::write(&hit, b"jpg").unwrap();
        prune(&data);
        assert!(hit.exists());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_recent_miss_is_remembered() {
        let data = temp("miss");
        let (_, miss) = files(&data.join("caratulas"), &track());
        std::fs::write(&miss, b"").unwrap();
        assert_eq!(find(&data, &track()), None);
        let _ = std::fs::remove_dir_all(data);
    }
}
