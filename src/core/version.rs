//! Comparación de versiones para el actualizador.

/// `1.2.0-dev.3` queda entre `1.1.x` y `1.2.0`.
fn parts(v: &str) -> [u64; 4] {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let (base, dev) = match clean.split_once("-dev.") {
        Some((base, n)) => (base, n.parse().unwrap_or(0)),
        None => (clean, u64::MAX),
    };
    let mut out = [0, 0, 0, dev];
    for (i, p) in base.split('.').take(3).enumerate() {
        out[i] = p.parse().unwrap_or(0);
    }
    out
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    parts(candidate) > parts(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numerically() {
        assert!(is_newer("v2.0.10", "2.0.9"));
        assert!(is_newer("2.0.0", "1.0.200"));
        assert!(!is_newer("v1.0.2", "1.0.2"));
        assert!(is_newer("1.1.0-dev.2", "1.1.0-dev.1"));
        assert!(is_newer("1.1.0", "1.1.0-dev.9"));
        assert!(is_newer("1.1.0-dev.1", "1.0.5"));
    }
}
