//! Prueba real de los buscadores de letras (la ejecuta la compilación en GitHub).
use ikers_music::lyrics::{search, Outcome, Request};

fn main() {
    let cases = [
        ("Despacito", "Luis Fonsi", "Despacito.mp3", 229.0),
        ("", "", "y2mate.com - Quevedo - BZRP Session 52 (letra) acortada.mp3", 95.0),
        ("", "", "Blinding Lights (Official Audio).mp3", 200.0),
        ("Bohemian Rhaps", "Queen", "x.mp3", 354.0),
        ("", "", "A Minecraft Movie Soundtrack _ Zero to Hero (Official Lyric Video) - BENEE _ WaterTower Music [B-yZJClWmUc].mp3", 150.0),
        ("", "", "Random - Full layout (GDGT FFA - R3) [rKYkv1-MDKc].mp3", 150.0),
    ];
    for (title, artist, filename, duration) in cases {
        let outcome = search(&Request {
            title: title.into(),
            artist: artist.into(),
            filename: filename.into(),
            duration,
            manual: None,
            allow_netease: true,
            lyrica_url: String::new(),
        });
        let what = match outcome {
            Outcome::Found(l) => {
                let v = &l.versions[0];
                let others: Vec<String> = l
                    .versions
                    .iter()
                    .skip(1)
                    .map(|v| format!("{} - {} ({:.0}s, {:?}, {:.2}, {} líneas)", v.artist, v.title, v.duration, v.length, v.score, v.synced.len()))
                    .collect();
                format!(
                    "{} - {} [{}] {} líneas, {:?}, {:.2}; otras: {}",
                    v.artist, v.title, v.source, v.synced.len(), v.length, v.score, others.join(" | ")
                )
            }
            Outcome::NotFound => "no encontrada".into(),
            Outcome::Offline => "sin respuesta".into(),
        };
        println!("::notice title=Letras {title}{filename}::{what}");
    }
}
