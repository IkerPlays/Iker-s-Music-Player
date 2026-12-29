//! Fuentes de letras. LRCLIB es la principal; iTunes sirve para averiguar
//! cuál es la canción original; NetEase (API no oficial) es el último recurso.

use crate::http::get_json;
use serde::{Deserialize, Deserializer};

/// `null` (o ausente) valen como el valor por defecto; un solo campo raro no debe tirar la respuesta.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d).unwrap_or_default().unwrap_or_default())
}

/// Lee cada fila por separado: las que no encajan se descartan y el resto se aprovecha.
fn rows<T: serde::de::DeserializeOwned>(values: Vec<serde_json::Value>) -> Vec<T> {
    values.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Candidate {
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
    pub source: &'static str,
}

#[derive(Debug)]
pub struct Original {
    pub title: String,
    pub artist: String,
    pub duration: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLib {
    #[serde(default, deserialize_with = "nullable")]
    track_name: String,
    #[serde(default, deserialize_with = "nullable")]
    artist_name: String,
    #[serde(default, deserialize_with = "nullable")]
    duration: Option<f64>,
    #[serde(default, deserialize_with = "nullable")]
    instrumental: bool,
    #[serde(default, deserialize_with = "nullable")]
    plain_lyrics: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    synced_lyrics: Option<String>,
}

impl From<LrcLib> for Candidate {
    fn from(r: LrcLib) -> Self {
        Candidate {
            title: r.track_name,
            artist: r.artist_name,
            duration: r.duration.unwrap_or(0.0),
            synced: r.synced_lyrics.filter(|s| !s.trim().is_empty()),
            plain: r.plain_lyrics.filter(|s| !s.trim().is_empty()),
            instrumental: r.instrumental,
            source: "LRCLIB",
        }
    }
}

pub fn lrclib_search(title: &str, artist: &str) -> Result<Vec<Candidate>, ureq::Error> {
    let url = "https://lrclib.net/api/search";
    if !artist.is_empty() {
        let found: Vec<serde_json::Value> = get_json(url, &[("track_name", title), ("artist_name", artist)], None)?;
        return Ok(rows::<LrcLib>(found).into_iter().map(Into::into).collect());
    }
    // Sin artista, la búsqueda libre y la de nombre de pista devuelven listas distintas: se juntan.
    let free: Result<Vec<serde_json::Value>, _> = get_json(url, &[("q", title)], None);
    let exact: Result<Vec<serde_json::Value>, _> = get_json(url, &[("track_name", title)], None);
    let (free, exact) = match (free, exact) {
        (Err(e), Err(_)) => return Err(e),
        (a, b) => (a.unwrap_or_default(), b.unwrap_or_default()),
    };
    let mut seen = std::collections::HashSet::new();
    let merged = rows::<LrcLib>(free.into_iter().chain(exact).collect())
        .into_iter()
        .filter(|r| seen.insert((r.track_name.clone(), r.artist_name.clone(), r.duration.map(|d| d as i64))))
        .map(Into::into)
        .collect();
    Ok(merged)
}

pub fn lrclib_free(text: &str) -> Result<Vec<Candidate>, ureq::Error> {
    let found: Vec<serde_json::Value> = get_json("https://lrclib.net/api/search", &[("q", text)], None)?;
    Ok(rows::<LrcLib>(found).into_iter().map(Into::into).collect())
}

/// Canciones de Newgrounds cuyo título se parece a `title` y traen la letra en la descripción.
pub fn newgrounds(title: &str) -> Result<Vec<Candidate>, ureq::Error> {
    newgrounds_n(title, 4)
}

/// Igual, pero mirando hasta `max` canciones (la búsqueda a mano enseña todas las que se llaman igual).
pub fn newgrounds_n(title: &str, max: usize) -> Result<Vec<Candidate>, ureq::Error> {
    let result = newgrounds_fetch(title, max);
    match &result {
        Err(ureq::Error::StatusCode(403 | 429 | 503)) => NG_BLOCKED.store(true, std::sync::atomic::Ordering::Relaxed),
        Ok(_) => NG_BLOCKED.store(false, std::sync::atomic::Ordering::Relaxed),
        _ => {}
    }
    result
}

/// Newgrounds tiene una comprobación anti-bots que rechaza a las apps. Una vez que lo ha hecho, la búsqueda
/// automática deja de insistir (la manual sí lo intenta) para no perder tiempo en cada canción.
static NG_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn newgrounds_blocked() -> bool {
    NG_BLOCKED.load(std::sync::atomic::Ordering::Relaxed)
}

fn newgrounds_fetch(title: &str, max: usize) -> Result<Vec<Candidate>, ureq::Error> {
    use super::newgrounds as ng;
    let url = format!("{}/search/conduct/audio", ng::SITE);
    let results = crate::http::get_text(&url, &[("terms", title)], 2 * 1024 * 1024)?;
    let pages: Vec<String> = ng::song_ids(&results)
        .into_iter()
        .take(max)
        .filter_map(|id| crate::http::get_text(&format!("{}/audio/listen/{id}", ng::SITE), &[], 2 * 1024 * 1024).ok())
        .collect();
    Ok(pages.iter().filter_map(|p| ng::candidate(p)).collect())
}

/// Catálogo de iTunes: convierte un nombre a medias en título/artista oficiales.
pub fn itunes(term: &str) -> Result<Vec<Original>, ureq::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Item {
        #[serde(default, deserialize_with = "nullable")]
        track_name: String,
        #[serde(default, deserialize_with = "nullable")]
        artist_name: String,
        #[serde(default, deserialize_with = "nullable")]
        track_time_millis: f64,
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        results: Vec<serde_json::Value>,
    }
    let page: Page = get_json(
        "https://itunes.apple.com/search",
        &[("term", term), ("entity", "song"), ("limit", "8")],
        None,
    )?;
    Ok(rows::<Item>(page.results)
        .into_iter()
        .map(|i| Original { title: i.track_name, artist: i.artist_name, duration: i.track_time_millis / 1000.0 })
        .collect())
}

/// Canciones de iTunes con la dirección de su carátula.
pub fn itunes_covers(term: &str) -> Result<Vec<(Original, String)>, ureq::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Item {
        #[serde(default, deserialize_with = "nullable")]
        track_name: String,
        #[serde(default, deserialize_with = "nullable")]
        artist_name: String,
        #[serde(default, deserialize_with = "nullable")]
        track_time_millis: f64,
        #[serde(default, deserialize_with = "nullable")]
        artwork_url100: String,
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        results: Vec<serde_json::Value>,
    }
    let page: Page = get_json(
        "https://itunes.apple.com/search",
        &[("term", term), ("entity", "song"), ("limit", "8")],
        None,
    )?;
    Ok(rows::<Item>(page.results)
        .into_iter()
        .filter(|i| i.artwork_url100.starts_with("https://"))
        .map(|i| {
            let big = i.artwork_url100.replace("100x100bb", "600x600bb");
            (Original { title: i.track_name, artist: i.artist_name, duration: i.track_time_millis / 1000.0 }, big)
        })
        .collect())
}

/// Catálogo de Deezer (API pública, sin clave): sirve para encontrar, entre las muchas canciones
/// con el mismo título, las que duran lo mismo que nuestro archivo.
pub fn deezer(title: &str, index: usize) -> Result<Vec<Original>, ureq::Error> {
    let q = format!("track:\"{}\"", title.replace('"', ""));
    let page: serde_json::Value = get_json(
        "https://api.deezer.com/search",
        &[("q", q.as_str()), ("limit", "100"), ("index", index.to_string().as_str())],
        None,
    )?;
    Ok(parse_deezer(&page))
}

fn parse_deezer(page: &serde_json::Value) -> Vec<Original> {
    #[derive(Deserialize)]
    struct Artist {
        #[serde(default, deserialize_with = "nullable")]
        name: String,
    }
    #[derive(Deserialize)]
    struct Item {
        #[serde(default, deserialize_with = "nullable")]
        title: String,
        #[serde(default, deserialize_with = "nullable")]
        duration: f64,
        artist: Option<Artist>,
    }
    let data = page.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default();
    rows::<Item>(data)
        .into_iter()
        .filter_map(|i| {
            let artist = i.artist?.name;
            (!i.title.is_empty() && !artist.is_empty()).then_some(Original { title: i.title, artist, duration: i.duration })
        })
        .collect()
}

pub struct NetEaseSong {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub duration: f64,
}

const NETEASE_REF: Option<&str> = Some("https://music.163.com/");

pub fn netease_search(text: &str) -> Result<Vec<NetEaseSong>, ureq::Error> {
    #[derive(Deserialize)]
    struct Artist {
        #[serde(default, deserialize_with = "nullable")]
        name: String,
    }
    #[derive(Deserialize)]
    struct Song {
        id: u64,
        #[serde(default, deserialize_with = "nullable")]
        name: String,
        #[serde(default, deserialize_with = "nullable")]
        artists: Vec<Artist>,
        #[serde(default, deserialize_with = "nullable")]
        duration: f64,
    }
    #[derive(Deserialize, Default)]
    struct Res {
        #[serde(default, deserialize_with = "nullable")]
        songs: Vec<serde_json::Value>,
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default, deserialize_with = "nullable")]
        result: Res,
    }
    let page: Page = get_json(
        "https://music.163.com/api/search/get",
        &[("s", text), ("type", "1"), ("limit", "10")],
        NETEASE_REF,
    )?;
    Ok(rows::<Song>(page.result.songs)
        .into_iter()
        .map(|s| NetEaseSong {
            id: s.id,
            title: s.name,
            artist: s.artists.into_iter().map(|a| a.name).collect::<Vec<_>>().join(", "),
            duration: s.duration / 1000.0,
        })
        .collect())
}

pub fn netease_lyrics(id: u64) -> Result<Option<String>, ureq::Error> {
    #[derive(Deserialize)]
    struct Lrc {
        lyric: Option<String>,
    }
    #[derive(Deserialize)]
    struct Page {
        lrc: Option<Lrc>,
    }
    let id = id.to_string();
    let page: Page = get_json(
        "https://music.163.com/api/song/lyric",
        &[("id", &id), ("lv", "1"), ("kv", "1"), ("tv", "-1")],
        NETEASE_REF,
    )?;
    Ok(page.lrc.and_then(|l| l.lyric))
}

/// Respaldo opcional: un servidor Lyrica (github.com/Wilooper/Lyrica, MIT)
/// montado por el usuario. Reúne varias fuentes; la app no depende de él.
pub fn lyrica(base: &str, title: &str, artist: &str) -> Result<Option<Candidate>, ureq::Error> {
    #[derive(Deserialize)]
    struct Timed {
        #[serde(default)]
        text: String,
        start_time: Option<f64>,
    }
    #[derive(Deserialize)]
    struct Data {
        #[serde(default)]
        title: String,
        #[serde(default)]
        artist: String,
        lyrics: Option<String>,
        timed_lyrics: Option<Vec<Timed>>,
    }
    #[derive(Deserialize)]
    struct Page {
        data: Option<Data>,
    }
    let url = format!("{}/lyrics/", base.trim_end_matches('/'));
    let page: Page = get_json(&url, &[("artist", artist), ("song", title), ("timestamps", "true")], None)?;
    Ok(page.data.map(|d| {
        let synced = d.timed_lyrics.map(|lines| {
            lines
                .into_iter()
                .filter_map(|l| {
                    let ms = l.start_time? as i64;
                    Some(format!("[{:02}:{:02}.{:03}]{}\n", ms / 60_000, ms / 1000 % 60, ms % 1000, l.text))
                })
                .collect::<String>()
        });
        Candidate {
            title: if d.title.is_empty() { title.to_string() } else { d.title },
            artist: if d.artist.is_empty() { artist.to_string() } else { d.artist },
            duration: 0.0,
            synced: synced.filter(|s| !s.is_empty()),
            plain: d.lyrics.filter(|s| !s.trim().is_empty()),
            instrumental: false,
            source: "Lyrica",
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_bad_row_does_not_lose_the_rest() {
        let values = vec![
            json!({"trackName": "Despacito", "artistName": "Luis Fonsi", "duration": 229.0, "syncedLyrics": "[00:01.00]hola", "plainLyrics": null}),
            json!({"trackName": null, "artistName": null, "duration": null, "instrumental": null}),
            json!({"trackName": 5, "duration": "no"}),
            json!("basura"),
            json!({"trackName": "Otra", "artistName": "X", "instrumental": true}),
        ];
        let found: Vec<Candidate> = rows::<LrcLib>(values).into_iter().map(Into::into).collect();
        // Solo se pierde la fila que no es un objeto; las de campos raros quedan vacías (puntúan 0).
        assert_eq!(found.len(), 4, "{found:?}");
        assert_eq!(found[0].title, "Despacito");
        assert_eq!(found[0].synced.as_deref(), Some("[00:01.00]hola"));
        assert!(found[0].plain.is_none());
        assert_eq!(found[1].title, "");
        assert_eq!(found[2].title, "");
        assert!(found[3].instrumental);
    }

    #[test]
    fn netease_rows_tolerate_nulls() {
        #[derive(Deserialize)]
        struct Artist {
            #[serde(default, deserialize_with = "nullable")]
            name: String,
        }
        let artists: Vec<Artist> = rows(vec![json!({"name": null}), json!({"name": "A"}), json!(3)]);
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[1].name, "A");
    }

    #[test]
    fn deezer_rows_tolerate_missing_and_null_fields() {
        let page = serde_json::json!({"data": [
            {"title": "Random", "duration": 203, "artist": {"name": "Silentroom"}},
            {"title": null, "duration": 100, "artist": {"name": "X"}},
            {"title": "Sin artista", "duration": 100},
            {"title": "Duración rara", "duration": null, "artist": {"name": null}},
            "basura"
        ]});
        let got = parse_deezer(&page);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].title.as_str(), got[0].artist.as_str(), got[0].duration), ("Random", "Silentroom", 203.0));
        assert!(parse_deezer(&serde_json::json!({"error": "x"})).is_empty());
    }
}
