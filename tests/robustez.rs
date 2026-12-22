//! Entradas aleatorias (incluido unicode raro): los parsers nunca deben entrar en pánico.
use ikers_music::core::{lrc, m3u, matching, version};
use ikers_music::{download_server::models::normalize_base, importer};

struct Azar(u64);
impl Azar {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn texto(&mut self) -> String {
        const PIEZAS: &[&str] = &[
            "[", "]", "00:", "12", ".", "-", " - ", "(", ")", "feat.", "ft.", "é", "ñ", "ß", "İ", "ǅ", "\u{202e}", "\u{0}", "\n", "\r\n", "\\", "/",
            "..", ":", "https://open.spotify.com/playlist/", "music.youtube.com/watch?v=", "?list=", "&", "#", "日本語", "😀", "\u{301}", "mp3", " ", "1e999",
            "99999999999999999999", "v", "1.2.3-dev.4", "#EXTM3U", "#EXTINF:", "<", ">", "'", "\"",
        ];
        let n = (self.next() % 14) as usize;
        (0..n).map(|_| PIEZAS[(self.next() % PIEZAS.len() as u64) as usize]).collect()
    }
}

#[test]
fn los_parsers_no_entran_en_panico() {
    let mut r = Azar(0x9E37_79B9_7F4A_7C15);
    for _ in 0..10_000 {
        let (a, b, c) = (r.texto(), r.texto(), r.texto());
        let lineas = lrc::parse(&a);
        let _ = lrc::active(&lineas, (r.next() % 10_000_000) as i64 - 1000);
        let _ = m3u::parse(&a);
        let _ = matching::normalize(&a);
        let _ = matching::contains_all(&a, &b);
        let _ = matching::similarity(&a, &b);
        let _ = matching::queries(&a, &b, &c);
        let _ = version::is_newer(&a, &b);
        let _ = importer::detect(&a);
        let _ = importer::safe_name(&a);
        let _ = importer::path_key(&a);
        let _ = normalize_base(&a);
        let _ = importer::parse_m3u(&a, std::path::Path::new("."));
    }
}
