//! Prueba real de los buscadores de letras (la ejecuta la compilación en GitHub).
use ikers_music::lyrics::{search, Outcome, Request};

fn main() {
    let cases = [
        ("", "", "A Minecraft Movie Soundtrack _ Zero to Hero (Official Lyric Video) - BENEE _ WaterTower Music [B-yZJClWmUc].mp3", 143.0),
        ("", "", "Random - Full layout (GDGT FFA - R3) [rKYkv1-MDKc].mp3", 140.0),
        ("", "", "Daft Punk - Random Access Memories - 05 - Instant Crush.mp3", 337.0),
        ("", "", "Billie Eilish - bad guy (Official Music Video) Billie Eilish.mp3", 194.0),
        ("", "", "Juice WRLD - Lucid Dreams (Dir. by @_ColeBennett_).mp3", 240.0),
        ("", "", "y2mate.com - Kendrick Lamar - HUMBLE._v8.mp3", 177.0),
        ("", "", "Spotify - Despacito - Luis Fonsi.mp3", 229.0),
        ("", "", "Lil Nas X - MONTERO (Call Me By Your Name) (Official Video).mp3", 137.0),
        ("", "", "Linkin Park - In The End (Official HD Music Video) [Hybrid Theory].mp3", 216.0),
        ("", "", "Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster).mp3", 213.0),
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
