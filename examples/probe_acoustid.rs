//! Comprueba que la clave de AcoustID funciona (una huella inventada no da canción, pero un error de clave sí falla).
use ikers_music::lyrics::fingerprint::{lookup, print, DEFAULT_KEY};
use std::io::Write;

fn main() {
    let rate = 11_025u32;
    let frames = rate * 30;
    let data = frames * 2;
    let mut v: Vec<u8> = Vec::new();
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
        let f = 220.0 * (1.0 + ((t * 2.0) as u32 % 5) as f64 * 0.25);
        v.extend((((t * f * std::f64::consts::TAU).sin() * 12_000.0) as i16).to_le_bytes());
    }
    let path = std::env::temp_dir().join("probe-acoustid.wav");
    std::fs::File::create(&path).unwrap().write_all(&v).unwrap();
    let p = print(std::fs::File::open(&path).unwrap(), "wav").expect("huella");
    let t = std::time::Instant::now();
    let r = lookup(DEFAULT_KEY, &p, true);
    let what = match r {
        Ok(None) => "clave aceptada, sin coincidencia (esperado con un tono)".to_string(),
        Ok(Some((t, a))) => format!("coincidencia inesperada: {a} - {t}"),
        Err(e) => format!("ERROR: {e}"),
    };
    println!("::notice title=AcoustID::{what} ({:.1}s)", t.elapsed().as_secs_f32());
}
