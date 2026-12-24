//! Cliente HTTP compartido.

use std::sync::OnceLock;
use std::time::Duration;

pub const USER_AGENT: &str = concat!(
    "IkersMusic/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/IkerPlays/Iker-s-Music-Player)"
);

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(8)))
                .user_agent(USER_AGENT)
                .build(),
        )
    })
}

/// GET que devuelve los bytes de un archivo (una carátula, por ejemplo), con un tope de tamaño.
pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>, ureq::Error> {
    let req = agent().get(url).config().timeout_global(Some(Duration::from_secs(15))).build();
    req.call()?.body_mut().with_config().limit(limit).read_to_vec()
}

/// GET que devuelve una página como texto, con un tope de tamaño.
pub fn get_text(url: &str, query: &[(&str, &str)], limit: u64) -> Result<String, ureq::Error> {
    let mut req = agent().get(url).config().timeout_global(Some(Duration::from_secs(12))).build();
    for (k, v) in query {
        req = req.query(k, v);
    }
    req.call()?.body_mut().with_config().limit(limit).read_to_string()
}

/// GET que devuelve JSON, con parámetros ya escapados.
pub fn get_json<T: serde::de::DeserializeOwned>(
    url: &str,
    query: &[(&str, &str)],
    referer: Option<&str>,
) -> Result<T, ureq::Error> {
    let mut req = agent().get(url).config().timeout_global(Some(Duration::from_secs(12))).build();
    for (k, v) in query {
        req = req.query(k, v);
    }
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    req.call()?.body_mut().with_config().limit(4 * 1024 * 1024).read_json()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Responde a cada petición con `body`; devuelve la URL.
    fn serve(status: &str, body: Vec<u8>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let status = status.to_string();
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = conn.read(&mut buf);
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = conn.write_all(head.as_bytes());
                let _ = conn.write_all(&body);
            }
        });
        url
    }

    #[test]
    fn reads_json_and_rejects_bad_answers() {
        let ok = serve("200 OK", br#"{"a":[1,2,3]}"#.to_vec());
        let v: serde_json::Value = get_json(&ok, &[("q", "ñandú & co")], None).unwrap();
        assert_eq!(v["a"][2], 3);

        let bad: Result<serde_json::Value, _> = get_json(&serve("200 OK", b"<html>no json</html>".to_vec()), &[], None);
        assert!(bad.is_err());
        let missing: Result<serde_json::Value, _> = get_json(&serve("404 Not Found", b"{}".to_vec()), &[], None);
        assert!(matches!(missing, Err(ureq::Error::StatusCode(404))));

        // Una respuesta gigante se corta en vez de llenar la memoria.
        let mut huge = b"[".to_vec();
        huge.extend(std::iter::repeat_n(b'1', 5 * 1024 * 1024));
        huge.extend(b"]");
        let big: Result<serde_json::Value, _> = get_json(&serve("200 OK", huge), &[], None);
        assert!(big.is_err());
    }
}
