//! Fuentes de letras. LRCLIB es la principal; iTunes sirve para averiguar
//! cuál es la canción original; NetEase (API no oficial) es el último recurso.

use crate::http::get_json;
use serde::Deserialize;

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
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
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
    let rows: Vec<LrcLib> = if artist.is_empty() {
        get_json(url, &[("q", title)], None)?
    } else {
        get_json(url, &[("track_name", title), ("artist_name", artist)], None)?
    };
    Ok(rows.into_iter().map(Into::into).collect())
}

pub fn lrclib_free(text: &str) -> Result<Vec<Candidate>, ureq::Error> {
    let rows: Vec<LrcLib> = get_json("https://lrclib.net/api/search", &[("q", text)], None)?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// Catálogo de iTunes: convierte un nombre a medias en título/artista oficiales.
pub fn itunes(term: &str) -> Result<Vec<Original>, ureq::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Item {
        #[serde(default)]
        track_name: String,
        #[serde(default)]
        artist_name: String,
        #[serde(default)]
        track_time_millis: f64,
    }
    #[derive(Deserialize)]
    struct Page {
        results: Vec<Item>,
    }
    let page: Page = get_json(
        "https://itunes.apple.com/search",
        &[("term", term), ("entity", "song"), ("limit", "8")],
        None,
    )?;
    Ok(page
        .results
        .into_iter()
        .map(|i| Original { title: i.track_name, artist: i.artist_name, duration: i.track_time_millis / 1000.0 })
        .collect())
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
        #[serde(default)]
        name: String,
    }
    #[derive(Deserialize)]
    struct Song {
        id: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        artists: Vec<Artist>,
        #[serde(default)]
        duration: f64,
    }
    #[derive(Deserialize, Default)]
    struct Res {
        #[serde(default)]
        songs: Vec<Song>,
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        result: Res,
    }
    let page: Page = get_json(
        "https://music.163.com/api/search/get",
        &[("s", text), ("type", "1"), ("limit", "10")],
        NETEASE_REF,
    )?;
    Ok(page
        .result
        .songs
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
