//! Subir a LRCLIB una letra sincronizada por ti.
//!
//! LRCLIB pide una prueba de trabajo para publicar: pide un reto (`prefix` y `target`),
//! se busca un número `nonce` tal que SHA-256(`prefix` + `nonce`) sea menor o igual que
//! `target`, y se manda en la cabecera `X-Publish-Token: prefix:nonce`.

use crate::core::lrc::Line;
use sha2::{Digest, Sha256};
use std::time::Duration;

/// `[mm:ss.xx]texto` por línea.
pub fn build_lrc(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|l| {
            let cs = (l.ms.max(0) + 5) / 10;
            format!("[{:02}:{:02}.{:02}]{}", cs / 6000, cs / 100 % 60, cs % 100, l.text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Busca el `nonce` del reto. `None` si el reto es raro o no aparece en `max` intentos.
pub fn solve(prefix: &str, target: &str, max: u64) -> Option<u64> {
    let target = hex_bytes(target)?;
    (0..max).find(|n| {
        let mut h = Sha256::new();
        h.update(prefix.as_bytes());
        h.update(n.to_string().as_bytes());
        let hash = h.finalize();
        hash.as_slice() <= target.as_slice()
    })
}

pub struct Song<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration: f64,
    pub plain: &'a str,
    pub synced: &'a str,
}

fn body(s: &Song) -> serde_json::Value {
    serde_json::json!({
        "trackName": s.title,
        "artistName": s.artist,
        "albumName": s.album,
        "duration": s.duration.round() as i64,
        "plainLyrics": s.plain,
        "syncedLyrics": s.synced,
    })
}

/// Publica la letra en `base` (normalmente `https://lrclib.net`).
pub fn publish(base: &str, s: &Song) -> Result<(), String> {
    if s.title.trim().is_empty() || s.artist.trim().is_empty() {
        return Err("LRCLIB necesita título y artista de la canción".into());
    }
    if s.duration < 1.0 {
        return Err("No se sabe lo que dura la canción".into());
    }
    let agent = crate::http::agent();
    let challenge: serde_json::Value = agent
        .post(&format!("{base}/api/request-challenge"))
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .send_empty()
        .map_err(|e| format!("No se pudo pedir el reto a LRCLIB: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("Respuesta rara de LRCLIB: {e}"))?;
    let prefix = challenge["prefix"].as_str().ok_or("LRCLIB no mandó el reto")?;
    let target = challenge["target"].as_str().ok_or("LRCLIB no mandó el reto")?;
    let nonce = solve(prefix, target, 2_000_000_000).ok_or("No se resolvió el reto de LRCLIB")?;
    let token = format!("{prefix}:{nonce}");
    let res = agent
        .post(&format!("{base}/api/publish"))
        .header("X-Publish-Token", &token)
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .send_json(body(s))
        .map_err(|e| format!("No se pudo subir a LRCLIB: {e}"))?;
    match res.status().as_u16() {
        200 | 201 => Ok(()),
        400 => Err("LRCLIB rechazó los datos (¿faltan título o artista?)".into()),
        s => Err(format!("LRCLIB respondió con error {s}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn el_lrc_lleva_minutos_segundos_y_centesimas() {
        let lines = vec![
            Line { ms: 0, text: "uno".into() },
            Line { ms: 61_230, text: "dos".into() },
            Line { ms: 3_599_996, text: "tres".into() },
        ];
        assert_eq!(build_lrc(&lines), "[00:00.00]uno\n[01:01.23]dos\n[60:00.00]tres");
        assert_eq!(crate::core::lrc::parse(&build_lrc(&lines[..2])), lines[..2].to_vec());
    }

    #[test]
    fn el_lrc_que_se_sube_se_vuelve_a_leer_igual() {
        let words = ["hola", "ñandú", "日本語", "love", "it's", "a-b", "x", "¿qué?"];
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..500 {
            let n = 4 + (next() % 30) as usize;
            let mut ms = 0i64;
            let lines: Vec<Line> = (0..n)
                .map(|_| {
                    ms += 10 * (1 + (next() % 900) as i64); // siempre en centésimas exactas y creciendo
                    let text = (0..1 + next() % 5).map(|_| words[(next() % words.len() as u64) as usize]).collect::<Vec<_>>().join(" ");
                    Line { ms, text }
                })
                .collect();
            assert_eq!(crate::core::lrc::parse(&build_lrc(&lines)), lines);
        }
    }

    #[test]
    fn la_prueba_de_trabajo_cumple_el_reto() {
        let target = "00FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF";
        let n = solve("abc", target, 1_000_000).unwrap();
        let mut h = Sha256::new();
        h.update(format!("abc{n}"));
        assert_eq!(h.finalize()[0], 0);
        assert!(solve("abc", "zz", 10).is_none());
        assert!(solve("abc", "", 10).is_none());
        // Un reto imposible no se queda dando vueltas.
        assert!(solve("abc", "0000000000000000000000000000000000000000000000000000000000000000", 1000).is_none());
    }

    /// Servidor de mentira: guarda lo que le llega y responde según la ruta.
    fn fake(publish_status: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = conn.read(&mut buf).unwrap_or(0);
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).to_string();
                    let Some((head, rest)) = text.split_once("\r\n\r\n") else { if n == 0 { break } else { continue } };
                    let want = head
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                        .unwrap_or(0);
                    if rest.len() >= want || n == 0 {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&data).to_string();
                let (status, body) = if text.starts_with("POST /api/request-challenge") {
                    ("200 OK", r#"{"prefix":"pre","target":"0FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"}"#)
                } else {
                    let _ = tx.send(text);
                    (publish_status, "")
                };
                let _ = conn.write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                        .as_bytes(),
                );
            }
        });
        (url, rx)
    }

    fn song() -> Song<'static> {
        Song { title: "Canción", artist: "Yo", album: "", duration: 200.4, plain: "uno\ndos", synced: "[00:01.00]uno\n[00:02.00]dos" }
    }

    #[test]
    fn publica_con_el_token_y_los_datos_de_la_cancion() {
        let (url, rx) = fake("201 Created");
        publish(&url, &song()).unwrap();
        let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(req.starts_with("POST /api/publish"), "{req}");
        let token = req.lines().find_map(|l| l.strip_prefix("x-publish-token: ").or_else(|| l.strip_prefix("X-Publish-Token: "))).unwrap();
        assert!(token.starts_with("pre:"), "{token}");
        let json: serde_json::Value = serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(json["trackName"], "Canción");
        assert_eq!(json["duration"], 200);
        assert!(req.contains("syncedLyrics"));
    }

    #[test]
    fn un_error_de_lrclib_se_cuenta_en_claro() {
        let (url, _rx) = fake("400 Bad Request");
        assert!(publish(&url, &song()).unwrap_err().contains("rechazó"));
        let (url, _rx) = fake("500 Internal Server Error");
        assert!(publish(&url, &song()).unwrap_err().contains("500"));
        let mut s = song();
        s.artist = " ";
        assert!(publish("http://127.0.0.1:1", &s).unwrap_err().contains("artista"));
    }
}
