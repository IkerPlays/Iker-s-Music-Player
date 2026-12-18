//! Limpieza de títulos y comparación difusa para encontrar la letra
//! aunque el archivo se llame de cualquier manera.

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// Lo que creemos saber de la canción antes de buscar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Length {
    /// Misma duración (±3 s).
    Exact,
    /// Parecida (±10 s).
    Close,
    /// Nuestro archivo es más corto: versión recortada.
    Cut,
    /// Nuestro archivo es más largo: intro, outro u otra versión.
    Longer,
    Unknown,
}

pub fn classify(ours: f64, theirs: f64) -> Length {
    if ours <= 0.0 || theirs <= 0.0 {
        return Length::Unknown;
    }
    match ours - theirs {
        d if d.abs() <= 3.0 => Length::Exact,
        d if d.abs() <= 10.0 => Length::Close,
        d if d < 0.0 => Length::Cut,
        _ => Length::Longer,
    }
}

/// Minúsculas, sin acentos ni signos, espacios simples.
pub fn normalize(s: &str) -> String {
    let folded: String = s
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '\'' | '’' | '´' | '`' => '\0',
            '&' => ' ',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .filter(|c| *c != '\0')
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Palabras que delatan "basura" dentro de paréntesis o corchetes.
const NOISE: &[&str] = &[
    "official", "oficial", "video", "videoclip", "audio", "lyric", "lyrics", "letra", "visualizer",
    "hd", "hq", "4k", "1080p", "720p", "mv", "remaster", "remastered", "prod", "feat", "ft",
    "con", "with", "explicit", "clean", "kbps", "download", "descarga", "sped", "slowed",
    "reverb", "nightcore", "8d", "short", "shorts", "edit", "cut", "acortada", "recortada",
    "cortada", "version", "full", "completa", "tiktok", "sub", "subtitulado", "color", "coded",
];

/// Sufijos sueltos (sin paréntesis) que se pueden recortar del final.
const TAILS: &[&str] = &[
    "official music video", "official video", "official audio", "video oficial", "audio oficial",
    "lyric video", "lyrics video", "con letra", "lyrics", "letra", "sped up", "speed up",
    "slowed reverb", "slowed and reverb", "slowed", "nightcore", "8d audio", "bass boosted",
    "short version", "radio edit", "acortada", "recortada", "cortada", "acortado", "recortado", "cortado", "shortened", "trimmed", "cut", "official", "oficial",
    "audio", "hd", "4k", "128kbps", "320kbps",
];

const SITES: &[&str] = &["spotifydown", "spotidownloader", "y2mate", "snaptik", "ytmp3", "mp3juice", "savefrom", "yt5s"];

fn is_noise(chunk: &str) -> bool {
    normalize(chunk).split(' ').any(|w| NOISE.contains(&w) || w.ends_with("kbps") || SITES.contains(&w))
}

fn drop_brackets(s: &str, everything: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let close = match chars[i] {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '【' => '】',
            c => {
                out.push(c);
                i += 1;
                continue;
            }
        };
        // Un paréntesis sin cerrar suele ser un nombre truncado.
        let end = chars[i + 1..].iter().position(|c| *c == close).map(|p| i + 1 + p);
        let stop = end.unwrap_or(chars.len());
        let inner: String = chars[i + 1..stop].iter().collect();
        if !everything && !is_noise(&inner) {
            out.push(' ');
            out.push_str(&inner);
        }
        i = stop + 1;
    }
    out
}

fn trim_tails(s: &str) -> String {
    let mut words: Vec<&str> = s.split_whitespace().collect();
    'again: loop {
        for tail in TAILS {
            let n = tail.split(' ').count();
            if words.len() > n && normalize(&words[words.len() - n..].join(" ")) == *tail {
                words.truncate(words.len() - n);
                continue 'again;
            }
        }
        if words.len() > 1 && matches!(words[words.len() - 1], "-" | "|" | "·" | "–" | "—") {
            words.pop();
            continue 'again;
        }
        return words.join(" ");
    }
}

/// Corta todo lo que venga tras "feat.", "ft." o "|".
fn drop_features(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let cut = words
        .iter()
        .position(|w| matches!(w.to_lowercase().trim_end_matches('.'), "feat" | "ft" | "featuring" | "|"))
        .filter(|p| *p > 0)
        .unwrap_or(words.len());
    words[..cut].join(" ")
}

fn tidy(s: &str, everything: bool) -> String {
    trim_tails(&drop_features(&drop_brackets(s, everything)))
        .trim_matches(|c: char| c.is_whitespace() || "-–—_|·.\"".contains(c))
        .to_string()
}

fn clean_filename(name: &str) -> String {
    let mut s = name.to_string();
    for ext in [".mp3", ".m4a", ".flac", ".ogg", ".opus", ".wav", ".aac", ".mp4", ".webm"] {
        if s.to_lowercase().ends_with(ext) {
            s.truncate(s.len() - ext.len());
        }
    }
    s = s.replace('_', " ").replace(['–', '—'], "-");
    // "01. ", "01 - ", "1-02 "
    let trimmed = s.trim_start();
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if (1..=3).contains(&digits) {
        let after = &trimmed[digits..];
        let rest = after.trim_start_matches([' ', '.', '-', ')']);
        let separated = after.starts_with(['.', ')']) || after.trim_start().starts_with('-') || (digits == 2 && trimmed.starts_with('0'));
        if separated && !rest.is_empty() {
            s = rest.to_string();
        }
    }
    s.split_whitespace()
        .filter(|w| {
            let n = normalize(w);
            !SITES.iter().any(|site| n.contains(site))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Todas las formas razonables de buscar esta canción, de la más fiable a la menos.
pub fn queries(tag_title: &str, tag_artist: &str, filename: &str) -> Vec<Query> {
    let mut out: Vec<Query> = Vec::new();
    let mut push = |title: String, artist: String| {
        let q = Query { title: title.trim().to_string(), artist: artist.trim().to_string() };
        if normalize(&q.title).chars().count() >= 2 && !out.contains(&q) {
            out.push(q);
        }
    };

    let artist = tidy(tag_artist, true);
    let artist = match normalize(&artist).as_str() {
        "unknown" | "unknown artist" | "artista desconocido" | "desconocido" => String::new(),
        _ => artist,
    };

    let file = clean_filename(filename);
    for source in [clean_filename(tag_title), file] {
        if source.is_empty() {
            continue;
        }
        for everything in [false, true] {
            let clean = tidy(&source, everything);
            if let Some((a, b)) = clean.split_once(" - ") {
                let (a, b) = (tidy(a, everything), tidy(b, everything));
                push(b.clone(), a.clone()); // "Artista - Título"
                push(a.clone(), b.clone()); // "Título - Artista"
                if !artist.is_empty() {
                    push(a, artist.clone());
                    push(b, artist.clone());
                }
            } else if let Some(i) = clean.to_lowercase().rfind(" by ").filter(|i| clean.is_char_boundary(*i)) {
                push(clean[..i].to_string(), clean.get(i + 4..).unwrap_or("").to_string());
                push(clean.clone(), artist.clone());
            } else {
                push(clean.clone(), artist.clone());
                push(clean, String::new());
            }
        }
    }
    // Delante, la forma oficial: es la que entienden los buscadores.
    let official: Vec<Query> = out
        .iter()
        .filter_map(|q| official_forms(&q.title).map(|title| Query { title, artist: q.artist.clone() }))
        .collect();
    for q in official.into_iter().rev() {
        if !out.contains(&q) {
            out.insert(0, q);
        }
    }
    out.truncate(8);
    out
}

fn is_session(word: &str) -> bool {
    word == "session" || word == "sessions"
}

/// Iguala formas de escribir lo mismo: "BZRP Session 52" y
/// "Bzrp Music Sessions, Vol. 52".
fn canonical(s: &str) -> String {
    let n = normalize(s);
    let sessions = n.split(' ').any(is_session);
    n.split(' ')
        .filter(|w| !(sessions && matches!(*w, "music" | "vol" | "volume" | "volumen")))
        .map(|w| match w {
            "bzrp" => "bizarrap",
            "sessions" => "session",
            w => w,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn numbers(s: &str) -> std::collections::BTreeSet<&str> {
    s.split(' ').filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit())).collect()
}

/// Variantes oficiales de nombres que se suelen abreviar.
fn official_forms(title: &str) -> Option<String> {
    let c = canonical(title);
    let words: Vec<&str> = c.split(' ').collect();
    let number = words.iter().find(|w| w.bytes().all(|b| b.is_ascii_digit()))?;
    (words.contains(&"bizarrap") && words.contains(&"session")).then(|| format!("Bzrp Music Sessions, Vol. {number}"))
}

/// Parecido entre dos textos, de 0 a 1.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (canonical(a), canonical(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (ca, cb): (String, String) = (a.replace(' ', ""), b.replace(' ', ""));
    if ca == cb {
        return 0.98;
    }
    let mut best = strsim::normalized_levenshtein(&a, &b).max(strsim::jaro_winkler(&a, &b) * 0.9);

    // Mismas palabras en otro orden.
    let wa: std::collections::BTreeSet<&str> = a.split(' ').collect();
    let wb: std::collections::BTreeSet<&str> = b.split(' ').collect();
    let common = wa.intersection(&wb).count() as f64;
    best = best.max(2.0 * common / (wa.len() + wb.len()) as f64);

    // Un nombre abreviado cuyas palabras están todas en el largo, con número.
    let (few, many) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    let (na, nb) = (numbers(&a), numbers(&b));
    if few.len() >= 3 && !na.is_empty() && !nb.is_empty() && few.is_subset(many) {
        best = best.max(0.9);
    }

    // Nombre truncado al descargar: "despaci" / "despacito".
    let (short, long) = if ca.len() <= cb.len() { (&ca, &cb) } else { (&cb, &ca) };
    let n = short.chars().count();
    if n >= 6 && long.starts_with(short.as_str()) {
        let ratio = n as f64 / long.chars().count() as f64;
        best = best.max(0.72 + 0.2 * ratio);
    }
    // La 52 no es la 53, por mucho que se parezca el resto.
    if !na.is_empty() && !nb.is_empty() && na.is_disjoint(&nb) {
        best = best.min(0.5);
    }
    best
}

/// Puntúa un candidato (0..1). Por debajo de `ACCEPT` no se usa solo.
pub fn score(q: &Query, title: &str, artist: &str, length: Length) -> f64 {
    let t = similarity(&q.title, title).max(similarity(&q.title, &tidy(title, true)) * 0.99);
    if t < 0.55 {
        return 0.0;
    }
    let a = if q.artist.is_empty() {
        None
    } else {
        let full = similarity(&q.artist, artist);
        let each = artist
            .split([',', '&', ';', '/'])
            .map(|one| similarity(&q.artist, one))
            .fold(0.0, f64::max);
        Some(full.max(each))
    };
    let bonus = match length {
        Length::Exact => 0.14,
        Length::Close => 0.09,
        Length::Cut => 0.04,
        Length::Longer => 0.02,
        Length::Unknown => 0.05,
    };
    match a {
        Some(a) if a >= 0.6 => t * 0.6 + a * 0.26 + bonus,
        // Artista distinto: solo vale si el título es casi clavado.
        Some(_) => t * 0.6 + bonus - 0.02,
        None => t * 0.74 + bonus,
    }
}

pub const ACCEPT: f64 = 0.66;

#[cfg(test)]
mod tests {
    use super::*;

    fn has(list: &[Query], title: &str, artist: &str) -> bool {
        list.iter().any(|q| normalize(&q.title) == normalize(title) && normalize(&q.artist) == normalize(artist))
    }

    #[test]
    fn cleans_youtube_and_download_junk() {
        let q = queries("", "", "01. Luis Fonsi - Despacito ft. Daddy Yankee (Official Video) [4K].mp3");
        assert!(has(&q, "Despacito", "Luis Fonsi"), "{q:?}");
        let q = queries("", "<unknown>", "y2mate.com_Quevedo_-_Columbia_letra_acortada.mp3");
        assert!(has(&q, "Columbia", "Quevedo"), "{q:?}");
    }

    #[test]
    fn handles_swapped_order_and_unclosed_brackets() {
        let q = queries("Columbia - Quevedo (Official Vid", "", "x.mp3");
        assert!(has(&q, "Columbia", "Quevedo"), "{q:?}");
    }

    #[test]
    fn keeps_meaningful_brackets_first() {
        let q = queries("Sweet Child (Of Mine)", "Guns", "a.mp3");
        assert_eq!(normalize(&q[0].title), "sweet child of mine");
    }

    #[test]
    fn fuzzy_and_truncated() {
        assert!(similarity("Despaci", "Despacito") > 0.8);
        assert!(similarity("Corazón partío", "corazon partio") > 0.99);
        assert!(similarity("Columbia", "Yellow") < 0.5);
    }

    #[test]
    fn abbreviated_session_names() {
        let q = queries("", "", "y2mate.com - Quevedo - BZRP Session 52 (letra) acortada.mp3");
        assert_eq!(q[0], Query { title: "Bzrp Music Sessions, Vol. 52".into(), artist: "Quevedo".into() }, "{q:?}");
        for query in &q[..2] {
            let right = score(query, "Quevedo: Bzrp Music Sessions, Vol. 52", "Bizarrap, Quevedo", Length::Cut);
            assert!(right >= ACCEPT, "{query:?} {right}");
        }
        let wrong = score(&q[0], "Bzrp Music Sessions, Vol. 53", "Bizarrap, Shakira", Length::Cut);
        assert!(wrong < ACCEPT, "{wrong}");
    }

    #[test]
    fn common_download_names_give_clean_queries() {
        let first = |f: &str| {
            let q = queries("", "", f);
            format!("{} | {}", q[0].artist, q[0].title)
        };
        for (file, want) in [
            ("Bad Bunny - Monaco (Video Oficial).mp3", "Bad Bunny | Monaco"),
            ("01 - Shakira - Hips Don't Lie (feat. Wyclef Jean).mp3", "Shakira | Hips Don't Lie"),
            ("ytmp3_Rauw Alejandro - Todo de Ti (Letra) [Official Audio].mp3", "Rauw Alejandro | Todo de Ti"),
            ("(Lyrics) Dua Lipa - Levitating.m4a", "Dua Lipa | Levitating"),
            ("Imagine Dragons - Believer [4K].mp3", "Imagine Dragons | Believer"),
            ("Karol G, Shakira - TQG (Official Video) acortada.mp3", "Karol G, Shakira | TQG"),
            ("Queen - Don't Stop Me Now (Remastered 2011).flac", "Queen | Don't Stop Me Now"),
            ("Coldplay - Yellow cut.mp3", "Coldplay | Yellow"),
            ("Rosalía - DESPECHÁ (Official Video).mp3", "Rosalía | DESPECHÁ"),
        ] {
            assert_eq!(first(file), want, "{file}");
        }
    }

    #[test]
    fn cut_version_still_accepted() {
        let q = Query { title: "Columbia".into(), artist: "Quevedo".into() };
        assert!(score(&q, "Columbia", "Quevedo", Length::Cut) >= ACCEPT);
        assert!(score(&q, "Columbia", "Otro Grupo", Length::Longer) < 0.7);
        assert_eq!(score(&q, "Yellow", "Quevedo", Length::Exact), 0.0);
    }
}
