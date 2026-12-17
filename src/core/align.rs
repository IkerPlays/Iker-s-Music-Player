//! Ajuste automático de la letra sincronizada al audio real.
//!
//! Cuando el archivo es una versión recortada (o con intro añadida), se prueba
//! a desplazar los tiempos de la letra y se elige el desplazamiento en el que
//! más comienzos de línea coinciden con entradas de voz.

/// Muestras de la envolvente por segundo.
pub const RATE: f64 = 20.0;

#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// Se suma a los tiempos de la letra.
    pub offset_ms: i64,
    /// 0..1; solo conviene aplicar el ajuste si `confident`.
    pub confidence: f64,
    pub confident: bool,
}

/// `envelope` es la energía de la banda vocal a `RATE` Hz.
/// `lines_ms` son los comienzos de las líneas con texto.
pub fn fit(envelope: &[f32], lines_ms: &[i64], original_secs: f64) -> Option<Fit> {
    let secs = envelope.len() as f64 / RATE;
    if secs < 15.0 || lines_ms.len() < 4 {
        return None;
    }
    // Subidas de energía: ahí suele entrar la voz.
    let onsets: Vec<f32> = (0..envelope.len())
        .map(|i| {
            let before = envelope[i.saturating_sub(6)..i].iter().sum::<f32>() / 6.0;
            let after = envelope[i..(i + 6).min(envelope.len())].iter().sum::<f32>() / 6.0;
            (after - before).max(0.0)
        })
        .collect();
    let mean = |v: &[f32]| v.iter().sum::<f32>() as f64 / v.len().max(1) as f64;
    let (base_onset, base_env) = (mean(&onsets), mean(envelope));
    if !base_env.is_finite() || base_env <= 1e-6 {
        return None;
    }

    // Un valor absurdo en la duración original no debe disparar la búsqueda.
    let diff = if original_secs.is_finite() && original_secs > 0.0 { (original_secs - secs).clamp(-900.0, 900.0) } else { 0.0 };
    // Recorte: offset en [-diff, 0]. Añadido: [0, -diff]. Con margen.
    let lo = (-diff).min(0.0) - 6.0;
    let hi = (-diff).max(0.0) + 6.0;

    let score = |off: f64| -> Option<f64> {
        let mut total = 0.0;
        let mut used = 0usize;
        for &ms in lines_ms {
            let t = ms as f64 / 1000.0 + off;
            if t < 0.0 || t >= secs - 0.5 {
                continue;
            }
            let i = (t * RATE) as usize;
            let near = onsets[i.saturating_sub(3)..(i + 4).min(onsets.len())]
                .iter()
                .fold(0.0f32, |a, b| a.max(*b)) as f64;
            let sung = mean(&envelope[i..(i + 30).min(envelope.len())]);
            total += (near - base_onset) / (base_env) + 0.6 * (sung - base_env) / base_env;
            used += 1;
        }
        // Con muy pocas líneas dentro cualquier cosa "coincide".
        (used >= 4.min(lines_ms.len())).then(|| total / (used as f64).sqrt())
    };

    let steps = ((hi - lo) * RATE) as usize;
    let all: Vec<(f64, f64)> = (0..=steps)
        .filter_map(|k| {
            let off = lo + k as f64 / RATE;
            score(off).map(|s| (off, s))
        })
        .collect();
    let &(best_off, best) = all.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;

    let avg = all.iter().map(|x| x.1).sum::<f64>() / all.len() as f64;
    let sd = (all.iter().map(|x| (x.1 - avg).powi(2)).sum::<f64>() / all.len() as f64).sqrt();
    // Segundo mejor pico lejos del primero.
    let second = all
        .iter()
        .filter(|x| (x.0 - best_off).abs() > 1.0)
        .map(|x| x.1)
        .fold(avg, f64::max);
    if !sd.is_finite() || !best.is_finite() || sd <= 1e-9 || best <= 0.0 {
        return None;
    }
    let z = (best - avg) / sd;
    let margin = (best - second) / sd;
    Some(Fit {
        offset_ms: (best_off * 1000.0).round() as i64,
        confidence: ((z / 6.0).min(1.0) * (0.5 + margin.min(1.0) / 2.0)).clamp(0.0, 1.0),
        confident: z > 3.0 && margin > 0.6,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Envolvente sintética: voz en cada línea (con huecos irregulares).
    fn envelope(lines: &[i64], from: f64, to: f64) -> Vec<f32> {
        (0..((to - from) * RATE) as usize)
            .map(|i| {
                let t = from + i as f64 / RATE;
                let voiced = lines.iter().any(|&l| {
                    let s = l as f64 / 1000.0;
                    t >= s && t < s + 1.8
                });
                if voiced { 1.0 } else { 0.1 }
            })
            .collect()
    }

    const LINES: &[i64] = &[10_000, 14_000, 19_500, 22_500, 31_000, 36_500, 40_000, 47_500, 52_000, 61_000, 66_500, 73_000, 80_500, 84_000, 95_000, 99_500];

    #[test]
    fn finds_where_a_cut_version_starts() {
        // El archivo es el trozo 30 s..90 s de una canción de 120 s.
        let env = envelope(LINES, 30.0, 90.0);
        let f = fit(&env, LINES, 120.0).unwrap();
        assert!((f.offset_ms + 30_000).abs() <= 200, "{f:?}");
        assert!(f.confident, "{f:?}");
    }

    #[test]
    fn silence_gives_nothing() {
        assert!(fit(&vec![0.0; 2000], LINES, 120.0).is_none());
    }

    #[test]
    fn odd_inputs_never_panic() {
        let mut x = 12345u32;
        let mut noise = |n: usize| -> Vec<f32> {
            (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    (x >> 8) as f32 / 16_777_216.0
                })
                .collect()
        };
        for len in [0, 1, 5, 299, 300, 301, 2000, 6000] {
            for orig in [0.0, 1.0, 10.0, 200.0, 1e9, -5.0] {
                let _ = fit(&noise(len), LINES, orig);
                let _ = fit(&noise(len), &[], orig);
                let _ = fit(&noise(len), &[-5_000, 0, i64::MAX / 4], orig);
            }
        }
        let nan = vec![f32::NAN; 2000];
        assert!(fit(&nan, LINES, 120.0).is_none_or(|f| !f.confident));
        let inf = vec![f32::INFINITY; 2000];
        assert!(fit(&inf, LINES, 120.0).is_none_or(|f| !f.confident));
    }
}
