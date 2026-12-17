//! Comparación de versiones para el actualizador.

fn parts(v: &str) -> [u64; 3] {
    let mut out = [0; 3];
    let clean = v.trim().trim_start_matches(['v', 'V']);
    for (i, p) in clean.split(['.', '-', '+']).take(3).enumerate() {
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
    }
}
