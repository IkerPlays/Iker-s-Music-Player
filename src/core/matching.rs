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

/// ¿Aparecen en `haystack` todas las palabras de `query`, en cualquier orden? Ambos ya normalizados.
pub fn contains_all(haystack: &str, query: &str) -> bool {
    query.split(' ').filter(|w| !w.is_empty()).all(|w| haystack.contains(w))
}

/// Palabras que delatan "basura" dentro de paréntesis o corchetes.
const NOISE: &[&str] = &[
    "official", "oficial", "video", "videoclip", "audio", "lyric", "lyrics", "letra", "visualizer",
    "hd", "hq", "4k", "1080p", "720p", "mv", "remaster", "remastered", "prod", "feat", "ft",
    "con", "with", "explicit", "clean", "kbps", "download", "descarga", "sped", "slowed",
    "reverb", "nightcore", "8d", "short", "shorts", "edit", "cut", "acortada", "recortada",
    "cortada", "version", "full", "completa", "tiktok", "sub", "subtitulado", "color", "coded",
    "dir", "directed", "produced", "visualiser", "animated", "teaser", "premiere", "exclusive", "60fps",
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

/// Los IDs de YouTube que añaden yt-dlp y otros: "[rKYkv1-MDKc]".
fn looks_like_video_id(s: &str) -> bool {
    s.chars().count() == 11
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && (s.chars().any(|c| c.is_ascii_digit() || c == '-' || c == '_')
            || s.chars().skip(1).any(|c| c.is_ascii_uppercase()) && s.chars().any(|c| c.is_ascii_lowercase()))
}

fn strip_video_ids(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(len) = rest[open..].find(']') else { break };
        let inner = &rest[open + 1..open + len];
        out.push_str(&rest[..open]);
        if !looks_like_video_id(inner) {
            out.push_str(&rest[open..=open + len]);
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out
}

/// Palabras de sello, canal, película o vídeo de juego: nunca son el título ni el artista.
const LABELS: &[&str] = &[
    "soundtrack", "ost", "records", "recordings", "vevo", "topic", "entertainment", "movie", "trailer",
    "gameplay", "layout", "gdgt", "ffa", "channel", "studios", "network", "films", "pictures", "youtube", "spotify",
];

fn is_label(seg: &str) -> bool {
    let n = normalize(seg);
    let words: Vec<&str> = n.split(' ').collect();
    words.iter().any(|w| LABELS.contains(w)) || (words.len() >= 2 && words.last() == Some(&"music"))
}

/// Parte un nombre en trozos por " - ", " | ", " : ", sin romper lo que va entre paréntesis.
fn split_segments(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut depth = 0i32;
    for word in s.split_whitespace() {
        if depth == 0 && matches!(word, "-" | "|" | ":" | "::" | "//" | "~" | "·" | "•") {
            out.push(cur.join(" "));
            cur.clear();
            continue;
        }
        for c in word.chars() {
            match c {
                '(' | '[' | '{' | '【' => depth += 1,
                ')' | ']' | '}' | '】' => depth = (depth - 1).max(0),
                _ => {}
            }
        }
        cur.push(word);
    }
    out.push(cur.join(" "));
    out.retain(|p| !p.is_empty());
    out
}

fn clean_filename(name: &str) -> String {
    let mut s = name.to_string();
    for ext in [".mp3", ".m4a", ".flac", ".ogg", ".opus", ".wav", ".aac", ".mp4", ".webm"] {
        if s.to_lowercase().ends_with(ext) {
            s.truncate(s.len() - ext.len());
        }
    }
    s = strip_video_ids(&s);
    // Las descargas de algunas webs repiten el archivo como "Título_v8".
    if let Some((head, tail)) = s.rsplit_once("_v") {
        if (1..=2).contains(&tail.len()) && tail.chars().all(|c| c.is_ascii_digit()) {
            s = head.to_string();
        }
    }
    // En los títulos de YouTube "|" se guarda como "_": separa partes, no es un espacio.
    s = s.replace(" _ ", " | ").replace('_', " ").replace(['–', '—'], "-").replace('｜', " | ").replace('（', " (").replace('）', ") ");
    // "Track 05 - ", "Pista 5. ": el número de pista con su palabra.
    {
        let trimmed = s.trim_start();
        for prefix in ["track ", "pista ", "tr. ", "no. "] {
            if let Some(head) = trimmed.get(..prefix.len()).filter(|h| h.eq_ignore_ascii_case(prefix)) {
                let _ = head;
                let after = &trimmed[prefix.len()..];
                let digits = after.chars().take_while(char::is_ascii_digit).count();
                if (1..=3).contains(&digits) {
                    let rest = after[digits..].trim_start_matches([' ', '.', '-', ')', ':']);
                    if !rest.is_empty() {
                        s = rest.to_string();
                    }
                }
                break;
            }
        }
    }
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
    let mut late: Vec<Query> = Vec::new();
    fn add(list: &mut Vec<Query>, title: String, artist: String) {
        let (mut title, artist) = (title.trim().to_string(), artist.trim().to_string());
        // El artista repetido al final ("bad guy Billie Eilish") no es parte del título.
        let k = artist.split_whitespace().count();
        let words: Vec<&str> = title.split_whitespace().collect();
        if k > 0 && words.len() > k && normalize(&words[words.len() - k..].join(" ")) == normalize(&artist) {
            title = words[..words.len() - k].join(" ");
        }
        let q = Query { title, artist };
        if normalize(&q.title).chars().count() >= 2 && !list.contains(&q) {
            list.push(q);
        }
    }

    let artist = tidy(tag_artist, true);
    let artist = match normalize(&artist).as_str() {
        "unknown" | "unknown artist" | "artista desconocido" | "desconocido" => String::new(),
        n if n.ends_with(" topic") => artist[..artist.len() - " - Topic".len().min(artist.len())].trim().to_string(),
        _ if is_label(&artist) => String::new(),
        _ => artist,
    };

    for source in [clean_filename(tag_title), clean_filename(filename)] {
        if source.is_empty() {
            continue;
        }
        for everything in [false, true] {
            let mut segs: Vec<String> = Vec::new();
            for part in split_segments(&source) {
                let part = tidy(&part, everything);
                // Los números de pista (05) no son ni título ni artista.
                let digits_only = normalize(&part).chars().all(|c| c.is_ascii_digit() || c == ' ');
                if normalize(&part).is_empty() || digits_only || segs.contains(&part) {
                    continue;
                }
                segs.push(part);
            }
            // Sellos, películas y canales no son el título ni el artista; se dejan para el final.
            let (bad, mut good): (Vec<String>, Vec<String>) = segs.iter().cloned().partition(|p| is_label(&tidy(p, true)));
            let bad = if good.is_empty() {
                good = segs.clone();
                Vec::new()
            } else {
                bad
            };
            match good.len() {
                0 => {}
                1 => {
                    let clean = &good[0];
                    if let Some(i) = clean.to_lowercase().rfind(" by ").filter(|i| clean.is_char_boundary(*i)) {
                        add(&mut out, clean[..i].to_string(), clean.get(i + 4..).unwrap_or("").to_string());
                    }
                    add(&mut out, clean.clone(), artist.clone());
                    add(&mut out, clean.clone(), String::new());
                    // "Artista: Título" (como los nombra LRCLIB): también se prueba partido.
                    if let Some((a, b)) = clean.split_once(": ").filter(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty()) {
                        add(&mut out, b.to_string(), a.to_string());
                        add(&mut out, a.to_string(), b.to_string());
                    }
                }
                n => {
                    // Con muchos trozos (Artista - Álbum - Pista - Título) interesan los dos primeros y el último.
                    if n > 3 {
                        let last = good[n - 1].clone();
                        good.truncate(2);
                        good.push(last);
                    }
                    let n = good.len().min(3);
                    for i in 0..n {
                        for j in i + 1..n {
                            add(&mut out, good[j].clone(), good[i].clone()); // "Artista - Título"
                            add(&mut out, good[i].clone(), good[j].clone()); // "Título - Artista"
                        }
                    }
                    for g in &good[..n] {
                        if !artist.is_empty() {
                            add(&mut out, g.clone(), artist.clone());
                        }
                    }
                    // El título solo: lo que sobra puede ser basura ("Full layout"), y entonces
                    // lo único fiable es el título y la duración.
                    for g in &good[..n] {
                        add(&mut late, g.clone(), String::new());
                    }
                }
            }
            for b in bad {
                add(&mut late, tidy(&b, true), String::new());
            }
        }
    }
    for q in late {
        if !out.contains(&q) {
            out.push(q);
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
    out.truncate(12);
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
    let mut t = similarity(&q.title, title).max(similarity(&q.title, &tidy(title, true)) * 0.99);
    // "Zero To Hero - From A Minecraft Movie Soundtrack": cualquier trozo puede ser el título.
    for part in split_segments(title) {
        if !is_label(&part) {
            t = t.max(similarity(&q.title, &tidy(&part, true)) * 0.99);
        }
    }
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
        // Un título corto y sin artista lo comparten muchas canciones: la duración decide.
        None if normalize(&q.title).split(' ').count() <= 2 && length == Length::Longer => (t * 0.74 + bonus) * 0.8,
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
    fn handles_album_tracks_and_repeated_artist() {
        let q = queries("", "", "Daft Punk - Random Access Memories - 05 - Instant Crush.mp3");
        assert!(has(&q, "Instant Crush", "Daft Punk"), "{q:?}");
        let q = queries("", "", "Billie Eilish - bad guy (Official Music Video) Billie Eilish.mp3");
        assert_eq!(q[0], Query { title: "bad guy".into(), artist: "Billie Eilish".into() }, "{q:?}");
        let q = queries("", "", "Spotify - Despacito - Luis Fonsi.mp3");
        assert!(has(&q, "Despacito", "Luis Fonsi") && q[0].title != "Spotify" && q[0].artist != "Spotify", "{q:?}");
    }

    #[test]
    fn search_words_match_in_any_order() {
        let hay = normalize("bad guy Billie Eilish When We All Fall Asleep");
        assert!(contains_all(&hay, &normalize("eilish bad")));
        assert!(contains_all(&hay, &normalize("  BAD   guy ")));
        assert!(contains_all(&hay, ""));
        assert!(!contains_all(&hay, &normalize("bad guy taylor")));
    }

    #[test]
    fn strips_track_words_and_fullwidth_marks() {
        let q = queries("", "", "Track 05 - Daft Punk - Instant Crush.mp3");
        assert!(has(&q, "Instant Crush", "Daft Punk"), "{q:?}");
        let q = queries("", "", "Pista 3. Quevedo - Columbia.mp3");
        assert!(has(&q, "Columbia", "Quevedo"), "{q:?}");
        let q = queries("", "", "Despacito（Official Video）｜Luis Fonsi.mp3");
        assert!(has(&q, "Despacito", "Luis Fonsi"), "{q:?}");
        // Un título que empieza por "Track" sin número no se toca.
        let q = queries("", "", "Track Star - Mooski.mp3");
        assert!(has(&q, "Track Star", "Mooski"), "{q:?}");
    }

    #[test]
    fn drops_credits_and_download_suffixes() {
        let q = queries("", "", "Juice WRLD - Lucid Dreams (Dir. by @_ColeBennett_).mp3");
        assert_eq!(q[0], Query { title: "Lucid Dreams".into(), artist: "Juice WRLD".into() }, "{q:?}");
        let q = queries("", "", "y2mate.com - Kendrick Lamar - HUMBLE._v8.mp3");
        assert_eq!(q[0], Query { title: "HUMBLE".into(), artist: "Kendrick Lamar".into() }, "{q:?}");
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

    #[test]
    fn youtube_names_with_ids_labels_and_underscores() {
        let q = queries("", "", "A Minecraft Movie Soundtrack _ Zero to Hero (Official Lyric Video) - BENEE _ WaterTower Music [B-yZJClWmUc].mp3");
        assert!(has(&q, "Zero to Hero", "BENEE"), "{q:?}");
        assert!(has(&q, "Zero to Hero", ""), "{q:?}");
        assert!(q.iter().all(|q| !q.title.contains("B-yZJClWmUc") && !q.artist.contains("B-yZJClWmUc")), "{q:?}");
        // Las dos formas razonables salen entre las primeras.
        let top: Vec<_> = q.iter().take(3).collect();
        assert!(top.iter().any(|q| normalize(&q.title) == "zero to hero"), "{q:?}");
    }

    #[test]
    fn game_level_videos_fall_back_to_title_only() {
        let q = queries("", "", "Random - Full layout (GDGT FFA - R3) [rKYkv1-MDKc].mp3");
        assert!(has(&q, "Random", ""), "{q:?}");
        assert!(q.iter().all(|q| !q.title.contains("rKYkv1") && !q.artist.contains("rKYkv1")), "{q:?}");
        // Con duración parecida, el título solo basta.
        let only = Query { title: "Random".into(), artist: String::new() };
        assert!(score(&only, "Random", "Sobrem", Length::Exact) >= ACCEPT);
        assert!(score(&only, "Random", "Otro", Length::Cut) >= ACCEPT);
    }

    #[test]
    fn colon_between_artist_and_title() {
        let q = queries("", "", "Bad Bunny: Tití Me Preguntó (Video Oficial).mp3");
        assert!(has(&q, "Tití Me Preguntó", "Bad Bunny"), "{q:?}");
        // El título entero sigue siendo una opción.
        assert!(has(&q, "Bad Bunny: Tití Me Preguntó", ""), "{q:?}");
    }

    #[test]
    fn video_ids_are_told_apart_from_words() {
        assert!(looks_like_video_id("rKYkv1-MDKc"));
        assert!(looks_like_video_id("B-yZJClWmUc"));
        assert!(!looks_like_video_id("Soundtracks"));
        assert!(!looks_like_video_id("Remastered"));
        assert!(!looks_like_video_id("Official Video"));
        assert_eq!(strip_video_ids("Title [Live] [dQw4w9WgXcQ]"), "Title [Live] ");
    }

    #[test]
    fn generic_short_titles_need_a_plausible_duration() {
        let q = Query { title: "Random".into(), artist: String::new() };
        assert!(score(&q, "Random", "Alguien", Length::Longer) < ACCEPT);
        let long = Query { title: "Zero to Hero".into(), artist: String::new() };
        assert!(score(&long, "Zero to Hero", "BENEE", Length::Longer) >= ACCEPT);
    }

    #[test]
    fn candidate_titles_with_movie_suffix_match() {
        let q = Query { title: "Zero to Hero".into(), artist: "BENEE".into() };
        for t in [
            "Zero to Hero (From \"A Minecraft Movie\" Soundtrack)",
            "Zero To Hero - From A Minecraft Movie Soundtrack",
            "Zero to Hero",
        ] {
            assert!(score(&q, t, "BENEE", Length::Exact) >= ACCEPT, "{t}");
        }
    }
}
