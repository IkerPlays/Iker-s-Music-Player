//! Letras que los artistas de Newgrounds ponen en la descripción de su canción.
//!
//! No hay API: se lee la página pública. Si Newgrounds cambia su HTML esto deja de
//! encontrar nada (y la búsqueda sigue con el resto de fuentes), nunca estropea la letra.

use super::providers::Candidate;

pub const SITE: &str = "https://www.newgrounds.com";

/// Números de canción (`/audio/listen/<id>`) de una página de resultados, sin repetir y en orden.
pub fn song_ids(html: &str) -> Vec<u64> {
    let mut ids = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("/audio/listen/") {
        rest = &rest[at + "/audio/listen/".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(id) = digits.parse::<u64>() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';').filter(|&i| i <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..semi];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// De HTML a texto con los saltos de línea que había.
fn text_of(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '<' {
            out.push(c);
            continue;
        }
        let Some(end) = html[i..].find('>') else { break };
        let tag = html[i + 1..i + end].trim().to_ascii_lowercase();
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if matches!(name.as_str(), "br" | "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4") {
            out.push('\n');
        }
        while chars.peek().is_some_and(|&(j, _)| j < i + end + 1) {
            chars.next();
        }
    }
    decode(&out)
}

/// Contenido de la etiqueta `<meta property|name="key" content="…">`.
fn meta(html: &str, key: &str) -> Option<String> {
    let mut rest = html;
    while let Some(at) = rest.find("<meta") {
        rest = &rest[at..];
        let end = rest.find('>')?;
        let tag = &rest[..end];
        if tag.contains(&format!("\"{key}\"")) {
            let c = tag.find("content=\"")? + "content=\"".len();
            let len = tag[c..].find('"')?;
            return Some(decode(&tag[c..c + len]));
        }
        rest = &rest[end..];
    }
    None
}

/// Descripción que el artista escribió: su bloque propio o, si no, el resumen de la página.
pub fn description(html: &str) -> String {
    if let Some(at) = html.find("id=\"author_comments\"") {
        let body = &html[at..];
        if let Some(open) = body.find('>') {
            // Hasta el cierre del bloque; los de dentro son `div` anidados raros, así que se corta
            // en el primer `</section>` o, a falta de él, a los 20 000 caracteres.
            let body = &body[open + 1..];
            let end = body.find("</section>").or_else(|| body.find("id=\"")).unwrap_or(body.len().min(20_000));
            return text_of(&body[..end]);
        }
    }
    meta(html, "og:description").map(|d| text_of(&d)).unwrap_or_default()
}

/// «Título» y «Artista» de la página (`Título by Artista - Newgrounds.com`).
pub fn title_artist(html: &str) -> (String, String) {
    let raw = meta(html, "og:title").or_else(|| {
        let a = html.find("<title>")? + "<title>".len();
        Some(decode(&html[a..a + html[a..].find("</title>")?]))
    });
    let raw = raw.unwrap_or_default();
    let raw = raw.split(" - Newgrounds").next().unwrap_or(&raw).trim().to_string();
    match raw.rsplit_once(" by ") {
        Some((t, a)) => (t.trim().to_string(), a.trim().to_string()),
        None => (raw, String::new()),
    }
}

fn is_lyrics_label(line: &str) -> bool {
    let l = line.trim().trim_matches(|c: char| !c.is_alphanumeric() && c != ':').to_lowercase();
    matches!(l.as_str(), "lyrics" | "lyrics:" | "letra" | "letra:" | "letras" | "letras:")
}

fn is_credits(line: &str) -> bool {
    let l = line.trim().to_lowercase();
    ["credits", "créditos", "thanks", "follow me", "support", "download", "socials", "links", "produced by", "mixed by", "art by"]
        .iter()
        .any(|k| l.starts_with(k))
}

/// ¿Parece una letra? Devuelve el texto limpio, una línea por verso.
pub fn lyrics_from(description: &str) -> Option<String> {
    let lines: Vec<&str> = description.lines().map(str::trim).collect();
    // Si hay un título «Lyrics:», la letra empieza ahí y acaba en los créditos.
    let (start, labelled) = match lines.iter().position(|l| is_lyrics_label(l)) {
        Some(i) => (i + 1, true),
        None => match lines.iter().position(|l| l.to_lowercase().strip_prefix("lyrics:").is_some_and(|r| !r.trim().is_empty())) {
            Some(i) => (i, true),
            None => (0, false),
        },
    };
    let mut verses: Vec<String> = Vec::new();
    let mut blank_run = 0;
    for (n, l) in lines[start..].iter().enumerate() {
        let l = if labelled && n == 0 { l.get(l.find(':').map_or(0, |c| c + 1)..).unwrap_or(l).trim() } else { l };
        if l.is_empty() {
            blank_run += 1;
            // Tras la letra suele venir un hueco y los créditos.
            if labelled && blank_run >= 3 {
                break;
            }
            continue;
        }
        if is_credits(l) && !verses.is_empty() {
            break;
        }
        blank_run = 0;
        let l = l.trim();
        // «[Verse 1]» y enlaces no son versos.
        if (l.starts_with('[') && l.ends_with(']')) || l.contains("http") || l.contains("www.") {
            continue;
        }
        verses.push(l.to_string());
    }
    let long = verses.iter().filter(|l| l.chars().count() > 90).count();
    // Con el título «Lyrics» basta con pocas líneas; sin él se exige que parezca una canción entera.
    if verses.len() < if labelled { 3 } else { 6 } || long * 10 > verses.len() * 3 {
        return None;
    }
    Some(verses.join("\n"))
}

/// Una canción de Newgrounds, ya leída, como candidata a dar su letra.
pub fn candidate(page: &str) -> Option<Candidate> {
    let text = lyrics_from(&description(page))?;
    let (title, artist) = title_artist(page);
    Some(Candidate { title, artist, duration: 0.0, synced: None, plain: Some(text), instrumental: false, source: "Newgrounds" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head>
<meta property="og:title" content="Fire &amp; Ice by SomeArtist">
<meta property="og:description" content="Corto resumen">
<title>Fire &amp; Ice by SomeArtist - Newgrounds.com</title></head><body>
<a href="/audio/listen/111">a</a><a href="/audio/listen/222?x=1">b</a><a href="/audio/listen/111">c</a>
<section><div id="author_comments"><p>Hola, esta es mi canción para el nivel de X.</p>
<p>Lyrics:<br>I walk alone &amp; I&#39;m fine<br>Under the burning sky<br>Every step is a line<br>I never ask why<br>
The fire in my heart<br>Is calling me home<br>Tearing worlds apart<br>I&#x27;m never alone</p>
<p>Credits<br>Art by Fulano<br>Follow me on twitter</p></div></section>
<div id="comments">otro</div></body></html>"#;

    #[test]
    fn saca_los_numeros_de_los_resultados() {
        assert_eq!(song_ids(PAGE), vec![111, 222]);
        assert!(song_ids("<html>nada</html>").is_empty());
    }

    #[test]
    fn lee_titulo_y_artista() {
        assert_eq!(title_artist(PAGE), ("Fire & Ice".into(), "SomeArtist".into()));
        assert_eq!(title_artist("<title>Solo - Newgrounds.com</title>"), ("Solo".into(), String::new()));
    }

    #[test]
    fn la_letra_de_la_descripcion_se_acepta_sin_los_creditos() {
        let c = candidate(PAGE).unwrap();
        let lyrics = c.plain.unwrap();
        let lines: Vec<&str> = lyrics.lines().collect();
        assert_eq!(lines.len(), 8);
        assert_eq!(lines[0], "I walk alone & I'm fine");
        assert_eq!(lines[7], "I'm never alone");
        assert!(!lyrics.contains("Credits") && !lyrics.contains("Hola"));
        assert_eq!(c.source, "Newgrounds");
    }

    #[test]
    fn una_descripcion_sin_letra_no_se_acepta() {
        assert!(lyrics_from("Gracias por escuchar!\nSígueme en mis redes").is_none());
        let story = "x ".repeat(80);
        assert!(lyrics_from(&format!("{story}\n{story}\n{story}\n{story}\n{story}\n{story}\n{story}")).is_none());
        assert!(candidate("<html></html>").is_none());
    }

    #[test]
    fn sin_etiqueta_lyrics_vale_una_descripcion_que_es_toda_letra() {
        let d = "uno dos\ntres cuatro\ncinco seis\nsiete ocho\nnueve diez\nonce doce\n[Coro]\ntrece catorce";
        assert_eq!(lyrics_from(d).unwrap().lines().count(), 7);
    }

    #[test]
    fn la_descripcion_real_de_violet_blue_se_entiende() {
        let d = "Yo! Here's the second track off my EP Hold Tight. Went with a bossa nova vibe.\n\n\nYou can check out the EP with the link below if ya want!\n\nhttps://linktr.ee/ajlasalle\n\nAs always, thanks for listening!\n\nPeace!\n\nAJ\n\n\n\nLyrics\n\nViolet Blue, I've got eyes for you\n\nThough nothing new, what I say is true\n\nRising Moon, is there room for two?\n\nHoping that these words I sing will reach you soon";
        assert_eq!(
            lyrics_from(d).unwrap(),
            "Violet Blue, I've got eyes for you\nThough nothing new, what I say is true\nRising Moon, is there room for two?\nHoping that these words I sing will reach you soon"
        );
    }

    #[test]
    fn el_html_roto_no_hace_panico() {
        for s in ["<", "<meta", "<meta property=\"og:title\"", "&", "&#99999999;", "id=\"author_comments\"", "<div id=\"author_comments\"><", "&amp"] {
            let _ = (song_ids(s), title_artist(s), description(s), candidate(s));
        }
    }

    #[test]
    fn el_lector_aguanta_miles_de_paginas_aleatorias() {
        let pieces = [
            "<", ">", "</", "<br>", "<p>", "</p>", "<meta ", "property=\"og:title\"", "content=\"", "\"", "&", ";", "&amp;", "&#", "x41;",
            "id=\"author_comments\"", "</section>", "/audio/listen/", "12", "Lyrics", ":", "\n", "\n\n", " by ", " - Newgrounds", "ñ", "é", "日本", "😀", "http://", "[Coro]",
            "verso uno", "otra línea", "Credits",
        ];
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..5_000 {
            let n = (next() % 40) as usize;
            let page: String = (0..n).map(|_| pieces[(next() % pieces.len() as u64) as usize]).collect();
            let _ = (song_ids(&page), title_artist(&page), description(&page), candidate(&page), lyrics_from(&page));
        }
    }
}
