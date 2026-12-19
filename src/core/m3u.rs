//! Listas M3U8: escribirlas y leerlas sin tocar disco ni interfaz.

/// Una canción de la lista: su ruta tal como se escribe, y lo que sabemos de ella.
pub struct Entry<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub artist: &'a str,
    pub seconds: f64,
}

/// Texto de un archivo `.m3u8` (UTF-8, con `#EXTINF` para que otros reproductores vean título y duración).
pub fn export(name: &str, entries: &[Entry]) -> String {
    let mut out = String::from("#EXTM3U\n");
    let name = name.replace(['\r', '\n'], " ");
    out.push_str(&format!("#PLAYLIST:{name}\n"));
    for e in entries {
        let label = match (e.artist.trim(), e.title.trim()) {
            ("", t) => t.to_string(),
            (a, t) => format!("{a} - {t}"),
        };
        let label = label.replace(['\r', '\n'], " ");
        let secs = if e.seconds > 0.0 { e.seconds.round() as i64 } else { -1 };
        out.push_str(&format!("#EXTINF:{secs},{label}\n{}\n", e.path.replace(['\r', '\n'], "")));
    }
    out
}

/// Las rutas de una lista M3U/M3U8, en orden. Ignora comentarios, líneas vacías y direcciones de Internet.
pub fn parse(text: &str) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter(|l| !l.contains("://"))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_extinf_with_artist_and_duration() {
        let text = export("Mi lista", &[Entry { path: "/m/a.mp3", title: "Uno", artist: "Ana", seconds: 200.4 }, Entry { path: "/m/b.mp3", title: "Dos", artist: "", seconds: 0.0 }]);
        assert_eq!(text, "#EXTM3U\n#PLAYLIST:Mi lista\n#EXTINF:200,Ana - Uno\n/m/a.mp3\n#EXTINF:-1,Dos\n/m/b.mp3\n");
    }

    #[test]
    fn line_breaks_in_names_cannot_inject_entries() {
        let text = export("x\n/etc/passwd", &[Entry { path: "/m/a.mp3\n/evil.mp3", title: "t\n#EXTINF:1,y", artist: "", seconds: 1.0 }]);
        assert_eq!(parse(&text), vec!["/m/a.mp3/evil.mp3".to_string()]);
    }

    #[test]
    fn reads_what_it_writes_and_skips_comments_and_urls() {
        let text = export("L", &[Entry { path: "C:\\Música\\a.mp3", title: "A", artist: "B", seconds: 5.0 }]);
        assert_eq!(parse(&text), vec!["C:\\Música\\a.mp3".to_string()]);
        let foreign = "\u{feff}#EXTM3U\n\n  rel/b.flac  \nhttps://radio.example/stream\n# comentario\n/abs/c.ogg\r\n";
        assert_eq!(parse(foreign), vec!["rel/b.flac".to_string(), "/abs/c.ogg".to_string()]);
    }
}
