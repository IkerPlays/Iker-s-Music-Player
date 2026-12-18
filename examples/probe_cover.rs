//! Comprueba la búsqueda de carátulas en Internet con los servicios reales.
use ikers_music::cover;
use ikers_music::library::Track;

fn main() {
    let data = std::env::temp_dir().join("probe-cover");
    let _ = std::fs::remove_dir_all(&data);
    let cases = [
        ("Zero to Hero", "BENEE", "A Minecraft Movie Soundtrack _ Zero to Hero (Official Lyric Video) - BENEE _ WaterTower Music [B-yZJClWmUc].mp3", 143.0),
        ("", "", "Daft Punk - Random Access Memories - 05 - Instant Crush.mp3", 337.0),
        ("", "", "Billie Eilish - bad guy (Official Music Video) Billie Eilish.mp3", 194.0),
        ("", "", "Random - Full layout (GDGT FFA - R3) [rKYkv1-MDKc].mp3", 140.0),
    ];
    for (title, artist, filename, duration) in cases {
        let t = Track { id: filename.into(), title: title.into(), artist: artist.into(), filename: filename.into(), duration, ..Default::default() };
        let started = std::time::Instant::now();
        let got = cover::find(&data, &t);
        println!("::notice title=Carátula {filename}::{} ({:.1}s)", got.map(|b| format!("{} bytes", b.len())).unwrap_or("sin carátula".into()), started.elapsed().as_secs_f32());
    }
}
