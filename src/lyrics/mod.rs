//! Búsqueda, puntuación y caché de letras.

pub mod fingerprint;
pub mod publish;
pub(crate) mod newgrounds;
pub(crate) mod providers;

use crate::core::matching::{self, Length, Query};
use crate::core::{align, lrc};
use providers::Candidate;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Un "no hay letra" solo se recuerda un día.
const MISS_TTL: u64 = 24 * 3600;
const CACHE_VERSION: u32 = 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub duration: f64,
    pub length: Length,
    pub score: f64,
    pub synced: Vec<lrc::Line>,
    pub plain: String,
    pub instrumental: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Lyrics {
    #[serde(default)]
    version: u32,
    pub versions: Vec<Version>,
    pub chosen: usize,
    /// Ajuste manual o automático, en ms (se suma a los tiempos).
    pub offset_ms: i64,
    /// Puntos fijados a mano: (índice de línea, ms reales).
    pub anchors: Vec<(usize, i64)>,
    pub auto_aligned: bool,
    /// Ya se comparó cada letra con el audio para elegir la buena.
    #[serde(default)]
    picked: bool,
    saved_at: u64,
}

impl Lyrics {
    /// Letra que venía con el archivo (.lrc o etiquetas).
    pub fn local(synced: Vec<lrc::Line>, text: String, duration: f64) -> Lyrics {
        let plain = if synced.is_empty() { text } else { String::new() };
        let version = Version {
            title: String::new(),
            artist: String::new(),
            source: "Del archivo".into(),
            duration,
            length: Length::Exact,
            score: 1.0,
            synced,
            plain,
            instrumental: false,
        };
        Lyrics { version: CACHE_VERSION, versions: vec![version], ..Default::default() }
    }

    pub fn current(&self) -> Option<&Version> {
        self.versions.get(self.chosen)
    }

    /// Líneas con los tiempos ya ajustados a este archivo, junto a su índice
    /// original (hace falta para fijar puntos a mano).
    pub fn timeline(&self, duration: f64) -> Vec<(usize, lrc::Line)> {
        let Some(v) = self.current() else { return Vec::new() };
        let mut anchors = self.anchors.clone();
        anchors.sort_unstable();
        let end = if duration > 0.0 { (duration * 1000.0) as i64 } else { i64::MAX };
        v.synced
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                // Cada ancla fija el desfase desde su línea hasta la siguiente ancla.
                let shift = anchors
                    .iter()
                    .rev()
                    .find(|a| a.0 <= i)
                    .or(anchors.first())
                    .and_then(|&(line, ms)| v.synced.get(line).map(|x| ms - x.ms))
                    .unwrap_or(self.offset_ms);
                let ms = l.ms + shift;
                (ms > -1500 && ms < end).then(|| (i, lrc::Line { ms: ms.max(0), text: l.text.clone() }))
            })
            .collect()
    }

    /// Una búsqueda manual ya trae lo que la persona quiere ver: no se reordena sola.
    pub fn keep_order(&mut self) {
        self.picked = true;
    }

    /// ¿Hay letras de canciones distintas y la primera no es una coincidencia clara?
    /// Entonces el propio audio puede decidir cuál es la buena.
    pub fn ambiguous(&self) -> bool {
        if self.picked || self.chosen != 0 || !self.anchors.is_empty() || self.offset_ms != 0 {
            return false;
        }
        let synced: Vec<&Version> = self.versions.iter().filter(|v| v.synced.len() >= 4).collect();
        let Some(first) = synced.first() else { return false };
        if first.score >= 0.9 && matches!(first.length, Length::Exact) {
            return false;
        }
        synced.iter().skip(1).any(|v| matching::similarity(&v.artist, &first.artist) < 0.6)
    }

    /// Compara los comienzos de línea de cada versión con la voz del audio y se queda
    /// con la que mejor encaja. Devuelve `true` si cambió la elegida.
    pub fn pick_by_audio(&mut self, envelope: &[f32]) -> bool {
        self.picked = true;
        let fits: Vec<(usize, align::Fit)> = self
            .versions
            .iter()
            .enumerate()
            .filter(|(_, v)| v.synced.len() >= 4)
            .filter_map(|(i, v)| {
                let starts: Vec<i64> = v.synced.iter().filter(|l| !l.text.is_empty()).map(|l| l.ms).collect();
                align::fit(envelope, &starts, v.duration).map(|f| (i, f))
            })
            .collect();
        let current = fits.iter().find(|(i, _)| *i == self.chosen).map_or(0.0, |x| x.1.confidence);
        let best = fits.iter().filter(|(_, f)| f.confident).max_by(|a, b| a.1.confidence.total_cmp(&b.1.confidence));
        match best {
            Some(&(i, f)) if i != self.chosen && f.confidence > current + 0.1 => {
                self.chosen = i;
                true
            }
            _ => false,
        }
    }

    /// Intenta cuadrar la letra con el audio. Devuelve `true` si cambió algo.
    pub fn auto_align(&mut self, envelope: &[f32]) -> bool {
        if !self.anchors.is_empty() || self.offset_ms != 0 {
            return false;
        }
        let Some(v) = self.current() else { return false };
        if v.synced.is_empty() || matches!(v.length, Length::Exact) {
            return false;
        }
        let starts: Vec<i64> = v.synced.iter().filter(|l| !l.text.is_empty()).map(|l| l.ms).collect();
        match align::fit(envelope, &starts, v.duration) {
            Some(f) if f.confident && f.offset_ms.abs() >= 400 => {
                self.offset_ms = f.offset_ms;
                self.auto_aligned = true;
                true
            }
            _ => false,
        }
    }
}

pub struct Request {
    pub title: String,
    pub artist: String,
    pub filename: String,
    pub duration: f64,
    /// Texto escrito por el usuario en "buscar otra letra".
    pub manual: Option<String>,
    pub allow_netease: bool,
    /// Dirección de un servidor Lyrica propio; vacía para no usarlo.
    pub lyrica_url: String,
}

#[derive(Debug)]
pub enum Outcome {
    Found(Lyrics),
    NotFound,
    /// Sin conexión o todos los servidores fallaron: no se guarda nada.
    Offline,
}

#[derive(Default)]
struct Search {
    found: Vec<Version>,
    answered: bool,
}

impl Search {
    fn take(&mut self, queries: &[Query], duration: f64, c: Candidate) {
        if c.synced.is_none() && c.plain.is_none() && !c.instrumental {
            return;
        }
        let length = matching::classify(duration, c.duration);
        let score = queries
            .iter()
            .enumerate()
            .map(|(i, q)| matching::score(q, &c.title, &c.artist, length) - i as f64 * 0.004)
            .fold(0.0, f64::max);
        if score < matching::ACCEPT {
            return;
        }
        let synced = c.synced.as_deref().map(lrc::parse).unwrap_or_default();
        let plain = c.plain.unwrap_or_else(|| {
            synced.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
        });
        if self.found.iter().any(|v| v.synced == synced && v.plain == plain) {
            return;
        }
        self.found.push(Version {
            title: c.title,
            artist: c.artist,
            source: c.source.to_string(),
            duration: c.duration,
            length,
            score,
            synced,
            plain,
            instrumental: c.instrumental,
        });
    }

    /// Añade una candidata tal cual, sin exigir que el título y el artista coincidan.
    fn push_listed(&mut self, c: Candidate, duration: f64) {
        let plain = c.plain.unwrap_or_default();
        if plain.trim().is_empty() || self.found.iter().any(|v| v.synced.is_empty() && v.plain == plain) {
            return;
        }
        self.found.push(Version {
            title: c.title,
            artist: c.artist,
            source: c.source.to_string(),
            duration: c.duration,
            length: matching::classify(duration, c.duration),
            score: 0.5,
            synced: Vec::new(),
            plain,
            instrumental: false,
        });
    }

    /// ¿Ya hay una letra sincronizada de la que fiarse?
    fn good(&self) -> bool {
        self.found.iter().any(|v| !v.synced.is_empty() && v.score >= 0.84)
    }

    fn feed<E>(&mut self, queries: &[Query], duration: f64, r: Result<Vec<Candidate>, E>) {
        if let Ok(list) = r {
            self.answered = true;
            for c in list {
                self.take(queries, duration, c);
            }
        }
    }

    /// Lanza varias búsquedas a la vez.
    fn lrclib(&mut self, queries: &[Query], duration: f64, batch: &[Query]) {
        let results: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|q| s.spawn(move || providers::lrclib_search(&q.title, &q.artist)))
                .collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        });
        for r in results {
            self.feed(queries, duration, r);
        }
    }
}

pub fn search(req: &Request) -> Outcome {
    let mut queries = match &req.manual {
        Some(text) => matching::queries(text, "", ""),
        None => matching::queries(&req.title, &req.artist, &req.filename),
    };
    if queries.is_empty() {
        return Outcome::NotFound;
    }
    let mut s = Search::default();
    // En manual queremos ver todas las versiones, sin exigir la duración.
    let duration = req.duration;

    // Sin artista, lo más probable es la versión original, no una versión de otro grupo.
    if queries.iter().all(|q| q.artist.is_empty()) {
        let q = &queries[0];
        if let Ok(list) = providers::itunes(&q.title) {
            s.answered = true;
            let best = list
                .into_iter()
                .map(|o| {
                    let score = queries
                        .iter()
                        .map(|q| matching::score(q, &o.title, &o.artist, matching::classify(duration, o.duration)))
                        .fold(0.0, f64::max);
                    (score, o)
                })
                .filter(|(score, _)| *score >= matching::ACCEPT)
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, o)) = best {
                queries.insert(0, Query { title: o.title, artist: o.artist });
            }
        }
    }

    for batch in queries.chunks(3) {
        s.lrclib(&queries, duration, batch);
        if s.good() {
            break;
        }
    }

    if !s.good() {
        // Búsqueda libre por si título y artista están mezclados.
        for q in queries.iter().take(3) {
            let free = format!("{} {}", q.artist, q.title);
            s.feed(&queries, duration, providers::lrclib_free(free.trim()));
            if s.good() {
                break;
            }
        }
    }

    if !s.good() {
        // Averiguar la canción original y volver a preguntar con sus datos.
        let mut official: Vec<(f64, Query)> = Vec::new();
        for q in queries.iter().take(3) {
            let Ok(list) = providers::itunes(format!("{} {}", q.title, q.artist).trim()) else { continue };
            s.answered = true;
            for o in list {
                let score = queries
                    .iter()
                    .map(|q| matching::score(q, &o.title, &o.artist, matching::classify(duration, o.duration)))
                    .fold(0.0, f64::max);
                let one = Query { title: o.title, artist: o.artist };
                if score >= matching::ACCEPT && !official.iter().any(|(_, x)| *x == one) {
                    official.push((score, one));
                }
            }
        }
        official.sort_by(|a, b| b.0.total_cmp(&a.0));
        let official: Vec<Query> = official.into_iter().map(|x| x.1).take(3).collect();
        if !official.is_empty() {
            // Los datos oficiales también cuentan para puntuar.
            let mut all = queries.clone();
            all.extend(official.clone());
            s.lrclib(&all, duration, &official);
        }
    }

    if !s.good() && duration > 0.0 {
        // Títulos sueltos y genéricos ("Random"): entre todas las canciones que se llaman así,
        // las que duran lo mismo que el archivo dan los artistas probables.
        let titles: Vec<&Query> = queries
            .iter()
            .filter(|q| q.artist.is_empty() && matching::normalize(&q.title).split(' ').count() <= 3)
            .take(2)
            .collect();
        let mut likely: Vec<(f64, Query)> = Vec::new();
        for q in titles {
            for index in [0, 100] {
                let Ok(list) = providers::deezer(&q.title, index) else { break };
                s.answered = true;
                let full = list.len() >= 100;
                for o in list {
                    let gap = (o.duration - duration).abs();
                    let one = Query { title: o.title.clone(), artist: o.artist.clone() };
                    if gap <= 6.0
                        && matching::similarity(&q.title, &o.title) >= 0.92
                        && !likely.iter().any(|(_, x)| matching::similarity(&x.artist, &one.artist) > 0.9)
                    {
                        likely.push((gap, one));
                    }
                }
                if !full {
                    break;
                }
            }
        }
        likely.sort_by(|a, b| a.0.total_cmp(&b.0));
        let likely: Vec<Query> = likely.into_iter().map(|x| x.1).take(6).collect();
        if !likely.is_empty() {
            let mut all = queries.clone();
            all.extend(likely.clone());
            for batch in likely.chunks(3) {
                s.lrclib(&all, duration, batch);
            }
        }
    }

    // A mano se enseñan todas las canciones de Newgrounds con ese nombre (hay muchas que se llaman
    // igual), aunque el artista no coincida: la persona elige cuál es.
    if let Some(text) = &req.manual {
        let mut terms = vec![text.trim().to_string()];
        terms.extend(queries.iter().take(2).map(|q| q.title.clone()));
        terms.dedup();
        for term in terms.iter().filter(|t| !t.is_empty()) {
            if let Ok(list) = providers::newgrounds_n(term, 8) {
                s.answered = true;
                for c in list {
                    s.push_listed(c, duration);
                }
            }
        }
    }

    // Muchas canciones de Newgrounds (las de Geometry Dash, por ejemplo) llevan la letra en la descripción.
    if !s.good() && s.found.iter().all(|v| v.synced.is_empty()) && !providers::newgrounds_blocked() {
        for q in queries.iter().take(2) {
            s.feed(&queries, duration, providers::newgrounds(&q.title));
            if !s.found.is_empty() {
                break;
            }
        }
    }

    if !s.good() && req.allow_netease {
        for q in queries.iter().take(2) {
            let text = format!("{} {}", q.title, q.artist);
            let Ok(songs) = providers::netease_search(text.trim()) else { continue };
            s.answered = true;
            let mut tried = 0;
            for song in songs {
                let length = matching::classify(duration, song.duration);
                if matching::score(q, &song.title, &song.artist, length) < matching::ACCEPT || tried == 3 {
                    continue;
                }
                tried += 1;
                let Ok(Some(text)) = providers::netease_lyrics(song.id) else { continue };
                if lrc::parse(&text).len() < 4 {
                    continue;
                }
                s.take(
                    &queries,
                    duration,
                    Candidate {
                        title: song.title,
                        artist: song.artist,
                        duration: song.duration,
                        synced: Some(text),
                        plain: None,
                        instrumental: false,
                        source: "NetEase",
                    },
                );
            }
            if s.good() {
                break;
            }
        }
    }

    // NetEase suele conocer al artista aunque LRCLIB no lo encuentre por el título: con ese dato se
    // vuelve a preguntar a LRCLIB, que tiene letras sincronizadas de más versiones (y de su duración).
    {
        let seeds: Vec<Query> = s
            .found
            .iter()
            .filter(|v| v.source == "NetEase" && !v.artist.is_empty())
            .take(2)
            .map(|v| Query { title: v.title.clone(), artist: v.artist.clone() })
            .collect();
        if !seeds.is_empty() {
            let mut all = queries.clone();
            all.extend(seeds.clone());
            s.lrclib(&all, duration, &seeds);
        }
    }

    if !s.good() && req.lyrica_url.starts_with("http") {
        for q in queries.iter().filter(|q| !q.artist.is_empty()).take(2) {
            if let Ok(found) = providers::lyrica(&req.lyrica_url, &q.title, &q.artist) {
                s.answered = true;
                if let Some(c) = found {
                    s.take(&queries, duration, c);
                }
            }
            if s.good() {
                break;
            }
        }
    }

    if s.found.is_empty() {
        return if s.answered { Outcome::NotFound } else { Outcome::Offline };
    }
    // Primero las sincronizadas, después por puntuación.
    s.found.sort_by(|a, b| {
        (!b.synced.is_empty())
            .cmp(&!a.synced.is_empty())
            .reverse()
            .then(b.score.total_cmp(&a.score))
    });
    s.found.sort_by_key(|v| v.synced.is_empty());
    s.found.truncate(6);
    Outcome::Found(Lyrics { version: CACHE_VERSION, versions: s.found, ..Default::default() })
}

pub struct Cache {
    dir: PathBuf,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Cache {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("letras");
        let _ = std::fs::create_dir_all(&dir);
        Cache { dir }
    }

    fn path(&self, key: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(key.as_bytes());
        let name: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{name}.json"))
    }

    pub fn load(&self, key: &str) -> Option<Lyrics> {
        let l: Lyrics = serde_json::from_slice(&std::fs::read(self.path(key)).ok()?).ok()?;
        let expired = l.versions.is_empty() && now().saturating_sub(l.saved_at) > MISS_TTL;
        // Lo que la persona ajustó a mano se conserva aunque cambie la detección.
        let by_hand = !l.versions.is_empty() && (!l.anchors.is_empty() || l.offset_ms != 0 || l.chosen != 0);
        ((l.version == CACHE_VERSION || by_hand) && !expired).then_some(l)
    }

    pub fn save(&self, key: &str, lyrics: &Lyrics) {
        let mut l = lyrics.clone();
        l.version = CACHE_VERSION;
        l.saved_at = now();
        if let Ok(json) = serde_json::to_vec(&l) {
            let _ = std::fs::write(self.path(key), json);
        }
    }

    pub fn save_miss(&self, key: &str) {
        self.save(key, &Lyrics::default());
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::create_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_canciones_con_el_mismo_titulo_salen_las_dos_en_la_busqueda_a_mano() {
        let c = |artist: &str, plain: &str| Candidate {
            title: "Fire".into(),
            artist: artist.into(),
            plain: Some(plain.into()),
            source: "Newgrounds",
            ..Default::default()
        };
        let mut s = Search::default();
        s.push_listed(c("Ana", "uno\ndos"), 200.0);
        s.push_listed(c("Beto", "tres\ncuatro"), 200.0);
        s.push_listed(c("Beto", "tres\ncuatro"), 200.0);
        s.push_listed(c("Sin letra", "  "), 200.0);
        assert_eq!(s.found.iter().map(|v| v.artist.as_str()).collect::<Vec<_>>(), ["Ana", "Beto"]);
    }

    fn lyrics() -> Lyrics {
        let synced = (0..6).map(|i| lrc::Line { ms: 10_000 * i, text: format!("l{i}") }).collect();
        Lyrics {
            versions: vec![Version {
                title: "a".into(), artist: "b".into(), source: "x".into(), duration: 60.0,
                length: Length::Cut, score: 1.0, synced, plain: String::new(), instrumental: false,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn offset_crops_lines_outside_the_file() {
        let mut l = lyrics();
        l.offset_ms = -20_000;
        let t = l.timeline(25.0);
        assert_eq!(t.first().unwrap().1.text, "l2");
        assert_eq!(t.last().unwrap().1.text, "l4");
    }

    #[test]
    fn anchors_give_piecewise_offsets() {
        let mut l = lyrics();
        l.anchors = vec![(3, 22_000), (1, 8_000)];
        let t = l.timeline(100.0);
        assert_eq!(t[0].1.ms, 8_000);
        assert_eq!(t[1].1.ms, 18_000);
        assert_eq!(t[2].1.ms, 22_000);
        assert_eq!(t[3].1.ms, 32_000);
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ikm-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cache_roundtrip_corruption_and_clear() {
        let d = temp("rt");
        let cache = Cache::new(&d);
        assert!(cache.load("cancion").is_none());
        cache.save("cancion", &lyrics());
        let back = cache.load("cancion").expect("guardada");
        assert_eq!(back.versions.len(), 1);
        assert_eq!(back.versions[0].synced.len(), 6);
        assert!(cache.load("otra").is_none());

        // Un archivo a medias (corte de luz) se ignora en vez de romper nada.
        std::fs::write(cache.path("cancion"), b"{\"versions\": [").unwrap();
        assert!(cache.load("cancion").is_none());

        cache.save("cancion", &lyrics());
        cache.clear();
        assert!(cache.load("cancion").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn misses_expire_but_hits_do_not() {
        let d = temp("miss");
        let cache = Cache::new(&d);
        cache.save_miss("nada");
        assert!(cache.load("nada").is_some(), "un fallo reciente se recuerda");
        let age = |cache: &Cache, key: &str| {
            let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(cache.path(key)).unwrap()).unwrap();
            v["saved_at"] = serde_json::json!(1);
            std::fs::write(cache.path(key), serde_json::to_vec(&v).unwrap()).unwrap();
        };
        age(&cache, "nada");
        assert!(cache.load("nada").is_none(), "un fallo viejo se vuelve a buscar");
        cache.save("hay", &lyrics());
        age(&cache, "hay");
        assert!(cache.load("hay").is_some(), "una letra encontrada no caduca");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn version(artist: &str, starts: &[i64], score: f64, length: Length) -> Version {
        Version {
            title: "Random".into(), artist: artist.into(), source: "x".into(), duration: 110.0, length, score,
            synced: starts.iter().map(|&ms| lrc::Line { ms, text: "la".into() }).collect(),
            plain: String::new(), instrumental: false,
        }
    }

    #[test]
    fn audio_picks_the_lyrics_that_fit_the_voice() {
        // Dos canciones llamadas igual: solo una coincide con dónde canta la voz.
        let right: Vec<i64> = vec![10_000, 14_000, 19_500, 22_500, 31_000, 36_500, 40_000, 47_500, 52_000, 61_000, 66_500, 73_000, 80_500, 84_000, 95_000, 99_500];
        let wrong: Vec<i64> = vec![5_000, 9_000, 16_000, 27_000, 33_000, 43_000, 49_000, 55_000, 58_000, 64_000, 70_000, 77_000, 88_000, 91_000, 102_000, 105_000];
        let env: Vec<f32> = (0..(110.0 * align::RATE) as usize)
            .map(|i| {
                let t = i as f64 / align::RATE;
                if right.iter().any(|&l| t >= l as f64 / 1000.0 && t < l as f64 / 1000.0 + 1.8) { 1.0 } else { 0.1 }
            })
            .collect();
        let mut l = Lyrics {
            versions: vec![version("Otra Persona", &wrong, 0.78, Length::Close), version("Sobrem", &right, 0.76, Length::Exact)],
            ..Default::default()
        };
        assert!(l.ambiguous());
        assert!(l.pick_by_audio(&env));
        assert_eq!(l.chosen, 1);
        assert!(!l.ambiguous(), "solo se decide una vez");
    }

    #[test]
    fn clear_matches_and_same_artist_skip_the_audio_check() {
        let starts: Vec<i64> = (0..8).map(|i| i * 9_000).collect();
        let sure = Lyrics {
            versions: vec![version("A", &starts, 0.97, Length::Exact), version("B", &starts, 0.8, Length::Exact)],
            ..Default::default()
        };
        assert!(!sure.ambiguous());
        let same = Lyrics {
            versions: vec![version("A", &starts, 0.7, Length::Close), version("A", &starts, 0.7, Length::Cut)],
            ..Default::default()
        };
        assert!(!same.ambiguous());
    }
}
