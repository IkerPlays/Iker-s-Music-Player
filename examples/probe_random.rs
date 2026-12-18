//! Explora de dónde sacar el artista de un título genérico ("Random" de Silentroom).
use ikers_music::http::get_json;

fn note(t: &str, m: String) {
    println!("::notice title={t}::{}", m.replace('%', "%25").replace('\n', "%0A"));
}

fn main() {
    // LRCLIB directo con el artista correcto.
    for (a, t) in [("Silentroom", "Random"), ("Silentroom", "random")] {
        let r: Result<serde_json::Value, _> = get_json("https://lrclib.net/api/search", &[("track_name", t), ("artist_name", a)], None);
        match r {
            Ok(v) => {
                let l: Vec<String> = v.as_array().map(|x| x.iter().map(|i| format!("{} - {} ({}s, sync={})", i["artistName"], i["trackName"], i["duration"], !i["syncedLyrics"].is_null())).collect()).unwrap_or_default();
                note(&format!("lrclib {a} {t}"), l.join(" | "));
            }
            Err(e) => note("lrclib error", e.to_string()),
        }
    }
    let r: Result<serde_json::Value, _> = get_json("https://lrclib.net/api/search", &[("q", "silentroom random")], None);
    if let Ok(v) = r {
        let l: Vec<String> = v.as_array().map(|x| x.iter().map(|i| format!("{} - {} ({}s)", i["artistName"], i["trackName"], i["duration"])).collect()).unwrap_or_default();
        note("lrclib q=silentroom random", l.join(" | "));
    }
    // Deezer: ¿en qué página de "Random" aparece?
    for index in [0usize, 100, 200, 300, 400, 500] {
        let r: Result<serde_json::Value, _> = get_json("https://api.deezer.com/search", &[("q", "track:\"Random\""), ("limit", "100"), ("index", &index.to_string())], None);
        match r {
            Ok(v) => {
                let data = v["data"].as_array().cloned().unwrap_or_default();
                let hits: Vec<String> = data.iter().filter(|i| i["artist"]["name"].as_str().unwrap_or("").to_lowercase().contains("silentroom")).map(|i| format!("{} ({}s)", i["title"], i["duration"])).collect();
                note(&format!("deezer Random index {index}"), format!("{} filas, total {}; silentroom: {}", data.len(), v["total"], hits.join(", ")));
            }
            Err(e) => note("deezer error", e.to_string()),
        }
    }
    let r: Result<serde_json::Value, _> = get_json("https://api.deezer.com/search", &[("q", "artist:\"Silentroom\" track:\"Random\"")], None);
    if let Ok(v) = r {
        let l: Vec<String> = v["data"].as_array().cloned().unwrap_or_default().iter().map(|i| format!("{} - {} ({}s)", i["artist"]["name"], i["title"], i["duration"])).collect();
        note("deezer artist+track", l.join(" | "));
    }
    // MusicBrainz (sin clave): grabaciones "Random" con su duración.
    let r: Result<serde_json::Value, _> = get_json("https://musicbrainz.org/ws/2/recording", &[("query", "recording:\"Random\" AND artist:\"Silentroom\""), ("fmt", "json"), ("limit", "10")], None);
    match r {
        Ok(v) => {
            let l: Vec<String> = v["recordings"].as_array().cloned().unwrap_or_default().iter().map(|i| format!("{} ({}ms)", i["title"], i["length"])).collect();
            note("musicbrainz silentroom random", l.join(" | "));
        }
        Err(e) => note("musicbrainz error", e.to_string()),
    }
    let r: Result<serde_json::Value, _> = get_json("https://musicbrainz.org/ws/2/recording", &[("query", "recording:\"Random\""), ("fmt", "json"), ("limit", "100")], None);
    if let Ok(v) = r {
        let rec = v["recordings"].as_array().cloned().unwrap_or_default();
        note("musicbrainz random total", format!("{} filas; count {}", rec.len(), v["count"]));
    }
}
