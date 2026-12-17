//! Formato LRC (letras con tiempos).

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Line {
    pub ms: i64,
    pub text: String,
}

/// Convierte `mm:ss.xx` (o `mm:ss:xx`) en milisegundos.
fn parse_stamp(s: &str) -> Option<i64> {
    let (min, rest) = s.split_once(':')?;
    let min: i64 = min.trim().parse().ok()?;
    let rest = rest.replacen(':', ".", 1);
    let secs: f64 = rest.trim().parse().ok()?;
    if !(0..=100_000).contains(&min) || !(0.0..60.0).contains(&secs) {
        return None;
    }
    Some(min * 60_000 + (secs * 1000.0).round() as i64)
}

/// Quita las marcas por palabra `<mm:ss.xx>` del LRC extendido.
fn strip_word_marks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('<') {
        match rest[open..].find('>') {
            Some(close) if parse_stamp(&rest[open + 1..open + close]).is_some() => {
                out.push_str(&rest[..open]);
                rest = &rest[open + close + 1..];
            }
            _ => {
                out.push_str(&rest[..open + 1]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(text: &str) -> Vec<Line> {
    let mut offset = 0i64;
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim().trim_start_matches('\u{feff}');
        let mut stamps = Vec::new();
        while let Some(body) = rest.strip_prefix('[') {
            let Some(end) = body.find(']') else { break };
            let tag = &body[..end];
            if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            } else if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse::<i64>().unwrap_or(0).clamp(-3_600_000, 3_600_000);
            } else if stamps.is_empty() && !tag.contains(':') {
                break; // "[Estribillo]" es texto, no una etiqueta.
            }
            rest = body[end + 1..].trim_start();
        }
        let text = strip_word_marks(rest);
        lines.extend(stamps.into_iter().map(|ms| Line { ms, text: text.clone() }));
    }
    for l in &mut lines {
        l.ms = (l.ms - offset).max(0);
    }
    lines.sort_by_key(|l| l.ms);
    lines
}

/// Índice de la línea que suena en `ms`, si ya empezó alguna.
pub fn active(lines: &[Line], ms: i64) -> Option<usize> {
    lines.partition_point(|l| l.ms <= ms).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_stamps_offset_and_word_marks() {
        let l = parse("[offset:500]\n[ar:x]\n[00:10.00][00:30.50] <00:10.00>hola <00:10.40>mundo\n[00:20] adiós");
        assert_eq!(l.len(), 3);
        assert_eq!(l[0], Line { ms: 9_500, text: "hola mundo".into() });
        assert_eq!(l[1].text, "adiós");
        assert_eq!(l[2].ms, 30_000);
        assert_eq!(active(&l, 0), None);
        assert_eq!(active(&l, 19_500), Some(1));
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for t in [
            "[99999999999999999999:00]x",
            "[9223372036854775807:59.999]x",
            "[offset:-9223372036854775808][00:01]x",
            "[offset:9223372036854775807][00:01]x",
            "[00:10.00",
            "[[[[00:10]]]]",
            "<00:01 sin cerrar",
            "[00:nan]x",
            "[00:inf]x",
            "\u{feff}[00:05]ñandú \u{1F600}",
            "",
        ] {
            let l = parse(t);
            assert!(l.iter().all(|x| x.ms >= 0));
        }
        assert_eq!(parse("\u{feff}[00:05]ñandú").len(), 1);
    }

    #[test]
    fn section_headers_are_text_and_colon_tags_are_metadata() {
        let l = parse("[Estribillo]\n[ti:Título]\n[00:01.5]a");
        assert_eq!(l.len(), 1);
        assert_eq!(l[0], Line { ms: 1_500, text: "a".into() });
    }
}
