//! Último recurso para saber qué canción es: su huella de audio (Chromaprint) contra
//! AcoustID. Es gratis, pero pide una clave personal de aplicación (acoustid.org/new-application).
//! Sirve cuando el nombre del archivo no tiene nada que ver con la canción.

/// Clave de aplicación de Iker's Music Player (las claves de aplicación de AcoustID van dentro de las apps).
/// Quien ponga la suya en Ajustes usa la suya.
pub const DEFAULT_KEY: &str = "RSRuu2D4jf";

use crate::decode::Stream;
use crate::http::get_json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use std::fs::File;

/// AcoustID recomienda huellas de unos 2 minutos.
const SECONDS: usize = 120;

pub struct Print {
    /// Duración del archivo entero, en segundos.
    pub duration: u32,
    pub text: String,
}

/// Huella de los primeros dos minutos. Es lento: usar en un hilo aparte.
pub fn print(file: File, extension: &str) -> Option<Print> {
    let mut s = Stream::open(file, extension)?;
    let (channels, rate) = (u32::from(s.channels.max(1)), s.rate);
    let total = s.duration.map(|d| d.as_secs() as u32);
    let want = rate as usize * channels as usize * SECONDS;
    let mut pcm: Vec<i16> = Vec::with_capacity(want.min(1 << 24));
    while pcm.len() < want {
        let Some(x) = s.sample() else { break };
        pcm.push((x.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    // Con menos de unos segundos no hay huella útil.
    if pcm.len() < rate as usize * channels as usize * 5 {
        return None;
    }
    let config = Configuration::preset_test2();
    let mut printer = Fingerprinter::new(&config);
    printer.start(rate, channels).ok()?;
    for chunk in pcm.chunks(16_384) {
        printer.consume(chunk);
    }
    printer.finish();
    let raw = printer.fingerprint();
    if raw.is_empty() {
        return None;
    }
    let duration = total.unwrap_or((pcm.len() / (rate as usize * channels as usize)) as u32);
    Some(Print { duration, text: URL_SAFE_NO_PAD.encode(FingerprintCompressor::from(&config).compress(raw)) })
}

/// Título y artista de la mejor coincidencia de una respuesta de AcoustID.
pub fn best(answer: &serde_json::Value) -> Option<(String, String)> {
    let mut results: Vec<&serde_json::Value> = answer.get("results")?.as_array()?.iter().collect();
    results.sort_by(|a, b| {
        let s = |x: &serde_json::Value| x.get("score").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
        s(b).total_cmp(&s(a))
    });
    for r in results {
        if r.get("score").and_then(serde_json::Value::as_f64).unwrap_or(0.0) < 0.6 {
            continue;
        }
        let Some(recordings) = r.get("recordings").and_then(serde_json::Value::as_array) else { continue };
        for rec in recordings {
            let title = rec.get("title").and_then(serde_json::Value::as_str).unwrap_or("").trim();
            let artist = rec
                .get("artists")
                .and_then(serde_json::Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.get("name")?.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            if !title.is_empty() && !artist.is_empty() {
                return Some((title.to_string(), artist));
            }
        }
    }
    None
}

/// Duraciones que se prueban en AcoustID: la del archivo y, si no hay respuesta, otras más largas.
/// AcoustID solo compara con grabaciones de duración parecida (unos ±7 s) y un archivo recortado
/// (un nivel de Geometry Dash, un trozo de vídeo…) dura menos que la canción original.
pub fn durations(file: u32) -> Vec<u32> {
    let file = file.max(10);
    (0..=22).map(|k| file + k * 12).collect()
}

fn ask(client: &str, print: &Print, duration: u32) -> Result<Option<(String, String)>, ureq::Error> {
    let duration = duration.to_string();
    let answer: serde_json::Value = get_json(
        "https://api.acoustid.org/v2/lookup",
        &[("client", client), ("duration", &duration), ("fingerprint", &print.text), ("meta", "recordings"), ("format", "json")],
        None,
    )?;
    Ok(best(&answer))
}

/// Pregunta a AcoustID; si el archivo está recortado, va probando duraciones mayores (3 consultas por
/// segundo como mucho, que es lo que permite el servicio).
pub fn lookup(client: &str, print: &Print, sweep: bool) -> Result<Option<(String, String)>, ureq::Error> {
    let all = durations(print.duration);
    let tries = if sweep { all.len() } else { 1 };
    for (n, d) in all.into_iter().take(tries).enumerate() {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
        match ask(client, print, d) {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => {}
            Err(e) if n == 0 => return Err(e),
            Err(_) => break,
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn wav(seconds: u32) -> Vec<u8> {
        let rate = 11_025u32;
        let frames = rate * seconds;
        let data = frames * 2;
        let mut v = Vec::new();
        v.extend(b"RIFF");
        v.extend((36 + data).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend((rate * 2).to_le_bytes());
        v.extend(2u16.to_le_bytes());
        v.extend(16u16.to_le_bytes());
        v.extend(b"data");
        v.extend(data.to_le_bytes());
        for i in 0..frames {
            let t = i as f64 / rate as f64;
            // Notas que cambian cada medio segundo: algo con "melodía".
            let f = 220.0 * (1.0 + ((t * 2.0) as u32 % 5) as f64 * 0.25);
            v.extend((((t * f * std::f64::consts::TAU).sin() * 12_000.0) as i16).to_le_bytes());
        }
        v
    }

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("ikm-fp-{name}-{}.wav", std::process::id()));
        std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    #[test]
    fn durations_grow_from_the_file_length() {
        let d = durations(140);
        assert_eq!(d[0], 140);
        assert!(d.windows(2).all(|w| w[1] - w[0] == 12));
        assert!(d.last().is_some_and(|&x| x >= 140 + 240));
        assert_eq!(durations(0)[0], 10);
    }

    #[test]
    fn fingerprints_are_stable_and_short_clips_are_refused() {
        let p = temp("ok", &wav(20));
        let a = print(File::open(&p).unwrap(), "wav").expect("huella");
        let b = print(File::open(&p).unwrap(), "wav").expect("huella");
        assert_eq!(a.text, b.text, "la misma canción da la misma huella");
        assert_eq!(a.duration, 20);
        assert!(a.text.len() > 20 && a.text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        let short = temp("short", &wav(2));
        assert!(print(File::open(&short).unwrap(), "wav").is_none());
        let _ = (std::fs::remove_file(p), std::fs::remove_file(short));
    }

    #[test]
    fn picks_the_best_scoring_recording() {
        let answer = serde_json::json!({"status": "ok", "results": [
            {"id": "a", "score": 0.4, "recordings": [{"title": "Otra", "artists": [{"name": "Nadie"}]}]},
            {"id": "b", "score": 0.97, "recordings": [
                {"id": "x"},
                {"title": "Random", "artists": [{"name": "Sobrem"}, {"name": "Silentroom"}]}
            ]}
        ]});
        assert_eq!(best(&answer), Some(("Random".into(), "Sobrem, Silentroom".into())));
        assert_eq!(best(&serde_json::json!({"results": [{"score": 0.3, "recordings": [{"title": "x", "artists": [{"name": "y"}]}]}]})), None);
        assert_eq!(best(&serde_json::json!({"status": "error"})), None);
        assert_eq!(best(&serde_json::json!({"results": [{"score": 0.9}]})), None);
        // Un resultado sin grabaciones no debe impedir usar el siguiente.
        let mixed = serde_json::json!({"results": [{"score": 0.99}, {"score": 0.8, "recordings": [{"title": "Random", "artists": [{"name": "Silentroom"}]}]}]});
        assert_eq!(best(&mixed), Some(("Random".into(), "Silentroom".into())));
    }
}
