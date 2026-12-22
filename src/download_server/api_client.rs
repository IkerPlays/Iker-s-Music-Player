//! Clientes HTTP: la API pública de Netlify (con tu API key) y el puente local (solo 127.0.0.1, con token).

use super::models::{normalize_base, JobView, LocalStatus};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// El PC no está ofreciendo el servicio (HTTP 503 con `status: offline`).
    Offline,
    Http(u16, String),
    Net(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Offline => f.write_str("El servidor de descargas está apagado."),
            ApiError::Http(401, _) => f.write_str("La API key no es válida. Revisa la clave en Ajustes."),
            ApiError::Http(_, m) => f.write_str(m),
            ApiError::Net(m) if is_dns(m) => f.write_str("No se encuentra el servidor. Mira que tengas Internet y que la dirección de Netlify esté bien escrita."),
            ApiError::Net(m) => write!(f, "Se cortó la conexión con el servidor ({m})"),
        }
    }
}

fn is_dns(m: &str) -> bool {
    let m = m.to_lowercase();
    ["failed to lookup", "dns", "name or service not known", "no such host", "nodename nor servname", "11001", "getaddrinfo"].iter().any(|k| m.contains(k))
}

fn agent(timeout: Duration, proxy: bool) -> ureq::Agent {
    let mut b = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .user_agent(crate::http::USER_AGENT);
    if !proxy {
        b = b.proxy(None); // el puente local nunca pasa por un proxy
    }
    ureq::Agent::new_with_config(b.build())
}

const MAX_JSON: u64 = 4 * 1024 * 1024;

fn call(agent: &ureq::Agent, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&Value>) -> Result<(u16, Value), ApiError> {
    let net = |e: ureq::Error| ApiError::Net(e.to_string());
    macro_rules! with_headers {
        ($req:expr) => {{
            let mut r = $req;
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            r
        }};
    }
    let mut resp = match method {
        // Un GET se puede repetir sin riesgo: un corte suelto de la red móvil no debe romper el seguimiento.
        "GET" => match with_headers!(agent.get(url)).call() {
            Ok(r) => r,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(600));
                with_headers!(agent.get(url)).call().map_err(net)?
            }
        },
        "DELETE" => with_headers!(agent.delete(url)).call().map_err(net)?,
        "POST" => with_headers!(agent.post(url)).send_json(body.unwrap_or(&json!({}))).map_err(net)?,
        _ => return Err(ApiError::Net("método no soportado".into())),
    };
    let code = resp.status().as_u16();
    let text = resp.body_mut().with_config().limit(MAX_JSON).read_to_string().map_err(net)?;
    Ok((code, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn explain(code: u16, body: &Value) -> ApiError {
    if code == 503 && body.get("status").and_then(Value::as_str) == Some("offline") {
        return ApiError::Offline;
    }
    let msg = match body.get("error").and_then(Value::as_str) {
        Some(m) => m.to_string(),
        // Sin JSON de la API: lo que contestó no es nuestra API (dirección mal escrita, sitio caído...).
        None => match code {
            404 | 405 => "Esa dirección no responde como la API del servidor. Revisa la dirección de Netlify en Ajustes.".into(),
            429 => "Demasiadas peticiones seguidas. Espera un momento y vuelve a intentarlo.".into(),
            500..=599 => format!("Netlify no pudo responder ahora mismo (HTTP {code}). Inténtalo de nuevo en un minuto."),
            _ => format!("Error HTTP {code}"),
        },
    };
    ApiError::Http(code, msg)
}

/// Una canción de la búsqueda de Spotify.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub url: String,
}

/// Escapa un texto para ponerlo en una dirección (`?q=`).
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// La API de Netlify: lo único que la app usa para crear y seguir descargas.
#[derive(Clone)]
pub struct Netlify {
    base: String,
    auth: String,
    short: ureq::Agent,
    long: ureq::Agent,
    /// Pausa base entre reintentos de un trozo (en las pruebas se acorta).
    retry_pause: Duration,
}

impl Netlify {
    #[cfg(test)]
    pub(crate) fn with_retry_pause(mut self, pause: Duration) -> Self {
        self.retry_pause = pause;
        self
    }

    pub fn new(base: &str, api_key: &str) -> Result<Self, String> {
        let base = normalize_base(base).ok_or("La dirección de Netlify debe empezar por https://")?;
        Ok(Netlify { base, auth: format!("Bearer {}", api_key.trim()), short: agent(Duration::from_secs(30), true), long: agent(Duration::from_secs(600), true), retry_pause: Duration::from_secs(2) })
    }

    fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ApiError> {
        let (code, v) = call(&self.short, method, &format!("{}{path}", self.base), &[("Authorization", &self.auth)], body)?;
        if (200..300).contains(&code) {
            Ok(v)
        } else {
            Err(explain(code, &v))
        }
    }

    /// `true` si Netlify ve el PC encendido.
    pub fn online(&self) -> Result<bool, ApiError> {
        Ok(self.json("GET", "/api/server/status", None)?.get("status").and_then(Value::as_str) == Some("online"))
    }

    /// Busca canciones en Spotify (hasta 15). Solo se aceptan resultados con una dirección de Spotify.
    pub fn search(&self, query: &str) -> Result<Vec<SearchHit>, ApiError> {
        let q = query.trim();
        if q.is_empty() || q.chars().count() > 100 || q.chars().any(char::is_control) {
            return Err(ApiError::Http(400, "Escribe entre 1 y 100 letras para buscar.".into()));
        }
        let v = self.json("GET", &format!("/api/search/spotify?q={}", url_encode(q)), None)?;
        let list = v.get("results").cloned().unwrap_or(Value::Array(Vec::new()));
        let hits: Vec<SearchHit> = serde_json::from_value(list).map_err(|e| ApiError::Net(e.to_string()))?;
        Ok(hits.into_iter().filter(|h| h.url.starts_with("https://open.spotify.com/track/") && !h.title.is_empty()).take(15).collect())
    }

    pub fn create_job(&self, engine_path: &str, url: &str) -> Result<JobView, ApiError> {
        let v = self.json("POST", &format!("/api/download/{engine_path}"), Some(&json!({ "url": url })))?;
        serde_json::from_value(v).map_err(|e| ApiError::Net(e.to_string()))
    }

    pub fn job(&self, id: &str) -> Result<JobView, ApiError> {
        let v = self.json("GET", &format!("/api/jobs/{id}"), None)?;
        serde_json::from_value(v).map_err(|e| ApiError::Net(e.to_string()))
    }

    pub fn cancel(&self, id: &str) -> Result<(), ApiError> {
        self.json("DELETE", &format!("/api/jobs/{id}"), None).map(|_| ())
    }

    /// Baja UNA canción a disco por trozos de 64 KB (nunca entera en memoria). Escribe en `.part` y renombra.
    /// Baja un archivo por trozos de 512 KiB con `Range`: cada trozo se reintenta solo, así un corte de la
    /// red no obliga a empezar de cero y ninguna petición dura lo bastante para que Netlify la corte.
    /// Si el servidor no entiende `Range` (puente antiguo), baja el archivo entero de una vez.
    pub fn download_file(&self, id: &str, index: u32, dest: &Path, limit: u64) -> Result<u64, ApiError> {
        let url = format!("{}/api/jobs/{id}/file?index={index}", self.base);
        let net = |e: std::io::Error| ApiError::Net(e.to_string());
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(net)?;
        }
        let part = dest.with_extension("part");
        let result = self.fill_part(&url, &part, limit);
        match result {
            Ok(n) => std::fs::rename(&part, dest).map(|_| n).map_err(net),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                Err(e)
            }
        }
    }

    fn fill_part(&self, url: &str, part: &Path, limit: u64) -> Result<u64, ApiError> {
        let net = |e: std::io::Error| ApiError::Net(e.to_string());
        let mut out = std::fs::File::create(part).map_err(net)?;
        let mut offset = 0u64;
        loop {
            let range = format!("bytes={offset}-{}", offset + SLICE - 1);
            let mut last = ApiError::Net("sin respuesta".into());
            let mut got = None;
            for attempt in 0..TRIES {
                if attempt > 0 {
                    std::thread::sleep(self.retry_pause * attempt);
                }
                match self.fetch_slice(url, &range, offset, limit) {
                    Ok(s) => {
                        got = Some(s);
                        break;
                    }
                    Err(e) if retryable(&e) => last = e,
                    Err(e) => return Err(e),
                }
            }
            let Some(slice) = got else { return Err(last) };
            match slice {
                Slice::Whole(data) => {
                    // El servidor ignoró Range: llegó el archivo entero.
                    out.write_all(&data).map_err(net)?;
                    return Ok(data.len() as u64);
                }
                Slice::Part { data, size } => {
                    if size > limit {
                        return Err(ApiError::Net("el archivo es demasiado grande".into()));
                    }
                    out.write_all(&data).map_err(net)?;
                    offset += data.len() as u64;
                    if offset >= size {
                        out.flush().map_err(net)?;
                        return Ok(offset);
                    }
                }
            }
        }
    }

    fn fetch_slice(&self, url: &str, range: &str, offset: u64, limit: u64) -> Result<Slice, ApiError> {
        let mut resp = self.long.get(url).header("Authorization", &self.auth).header("Range", range).call().map_err(|e| ApiError::Net(e.to_string()))?;
        let code = resp.status().as_u16();
        match code {
            206 => {
                let size = resp.headers().get("content-range").and_then(|v| v.to_str().ok()).and_then(parse_content_range);
                let Some((start, size)) = size else { return Err(ApiError::Net("respuesta de trozo sin Content-Range".into())) };
                if start != offset {
                    return Err(ApiError::Net("el trozo no empieza donde tocaba".into()));
                }
                let data = resp.body_mut().with_config().limit(SLICE + 4096).read_to_vec().map_err(|e| ApiError::Net(e.to_string()))?;
                if data.is_empty() {
                    return Err(ApiError::Net("trozo vacío".into()));
                }
                if size > limit {
                    return Err(ApiError::Http(413, "el archivo es demasiado grande".into()));
                }
                Ok(Slice::Part { data, size })
            }
            200 => {
                if offset != 0 {
                    return Err(ApiError::Net("el servidor dejó de aceptar trozos".into()));
                }
                // Se vuelca a un búfer acotado: así un corte a mitad se reintenta limpio.
                let data = resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| ApiError::Net(e.to_string()))?;
                Ok(Slice::Whole(data))
            }
            _ => {
                let text = resp.body_mut().with_config().limit(MAX_JSON).read_to_string().unwrap_or_default();
                Err(explain(code, &serde_json::from_str(&text).unwrap_or(Value::Null)))
            }
        }
    }
}

const SLICE: u64 = 512 * 1024;
const TRIES: u32 = 5;

enum Slice {
    Part { data: Vec<u8>, size: u64 },
    Whole(Vec<u8>),
}

/// ¿Merece la pena repetir? Cortes de red y errores del servidor sí; clave mala, archivo inexistente o demasiado grande no.
fn retryable(e: &ApiError) -> bool {
    match e {
        ApiError::Net(_) | ApiError::Offline => true,
        ApiError::Http(c, _) => *c >= 500 || *c == 429,
    }
}

/// `bytes 0-1048575/3400000` → (0, 3400000)
fn parse_content_range(v: &str) -> Option<(u64, u64)> {
    let rest = v.trim().strip_prefix("bytes ")?;
    let (range, size) = rest.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    Some((start.trim().parse().ok()?, size.trim().parse().ok()?))
}

/// El puente local: solo se habla con él por 127.0.0.1 y con el token de este arranque.
pub struct Local {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Local {
    pub fn new(port: u16, token: &str) -> Self {
        Local { base: format!("http://127.0.0.1:{port}"), token: token.to_string(), agent: agent(Duration::from_secs(6), false) }
    }

    pub fn status(&self) -> Result<LocalStatus, ApiError> {
        let (code, v) = call(&self.agent, "GET", &format!("{}/local/status", self.base), &[("X-Local-Token", &self.token)], None)?;
        if code != 200 {
            return Err(explain(code, &v));
        }
        serde_json::from_value(v).map_err(|e| ApiError::Net(e.to_string()))
    }

    pub fn shutdown(&self) -> Result<(), ApiError> {
        let (code, v) = call(&self.agent, "POST", &format!("{}/local/shutdown", self.base), &[("X-Local-Token", &self.token)], None)?;
        if code == 202 || code == 200 {
            Ok(())
        } else {
            Err(explain(code, &v))
        }
    }
}

#[cfg(test)]
pub(crate) mod mock {
    //! Servidor HTTP mínimo para las pruebas: una función decide la respuesta de cada petición.
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    pub struct Seen {
        pub headers: String,
    }

    /// Como `serve`, pero el manejador ve toda la petición (con cabeceras) y puede poner cabeceras en la respuesta.
    pub fn serve_raw(handler: impl Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + 'static) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut buf = vec![0u8; 16384];
                let n = conn.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let (status, headers, body) = handler(&head);
                let mut out = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                for (k, v) in headers {
                    out.push_str(&format!("{k}: {v}\r\n"));
                }
                out.push_str("\r\n");
                let _ = conn.write_all(out.as_bytes());
                let _ = conn.write_all(&body);
            }
        });
        url
    }

    pub fn serve(handler: impl Fn(&str) -> (u16, String, Vec<u8>) + Send + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut buf = vec![0u8; 16384];
                let n = conn.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = head.lines().next().unwrap_or("").to_string();
                let key = line.rsplit_once(' ').map(|x| x.0).unwrap_or("").to_string();
                log.lock().unwrap().push(Seen { headers: head.clone() });
                let (status, ctype, body) = handler(&key);
                let _ = conn.write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = conn.write_all(&body);
            }
        });
        (url, seen)
    }
}

#[cfg(test)]
mod tests {
    use super::mock::serve;
    use super::*;

    const KEY: &str = "k-aaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn json_body(v: &str) -> (u16, String, Vec<u8>) {
        (200, "application/json".into(), v.as_bytes().to_vec())
    }

    #[test]
    fn netlify_flow_and_errors() {
        let (url, seen) = serve(|req| match req {
            "GET /api/server/status" => json_body(r#"{"status":"online"}"#),
            "POST /api/download/spotify" => (202, "application/json".into(), br#"{"id":"0123456789abcdef","status":"QUEUED"}"#.to_vec()),
            "GET /api/jobs/0123456789abcdef" => json_body(r#"{"id":"0123456789abcdef","status":"PROCESSING","progress":40}"#),
            "DELETE /api/jobs/0123456789abcdef" => json_body(r#"{"status":"CANCELLED"}"#),
            "GET /api/jobs/ffffffffffffffff" => (503, "application/json".into(), br#"{"status":"offline","error":"Download server is currently offline"}"#.to_vec()),
            "GET /api/jobs/eeeeeeeeeeeeeeee" => (401, "application/json".into(), br#"{"error":"API key missing or invalid"}"#.to_vec()),
            _ => (404, "application/json".into(), br#"{"error":"No existe"}"#.to_vec()),
        });
        let n = Netlify::new(&url, KEY).unwrap();
        assert!(n.online().unwrap());
        let j = n.create_job("spotify", "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M").unwrap();
        assert_eq!(j.status, "QUEUED");
        assert_eq!(n.job(&j.id).unwrap().progress, 40);
        n.cancel(&j.id).unwrap();
        assert_eq!(n.job("ffffffffffffffff").unwrap_err(), ApiError::Offline);
        assert!(matches!(n.job("eeeeeeeeeeeeeeee").unwrap_err(), ApiError::Http(401, _)));
        assert!(n.job("eeeeeeeeeeeeeeee").unwrap_err().to_string().contains("API key"));
        assert!(seen.lock().unwrap().iter().all(|s| s.headers.contains(&format!("authorization: Bearer {KEY}")) || s.headers.contains(&format!("Authorization: Bearer {KEY}"))));
        assert!(Netlify::new("http://evil.com", KEY).is_err());
    }

    #[test]
    fn errors_without_api_body_are_explained_in_plain_words() {
        let e = explain(404, &Value::Null).to_string();
        assert!(e.contains("dirección de Netlify"), "{e}");
        assert!(explain(502, &Value::Null).to_string().contains("Netlify no pudo responder"));
        assert!(explain(429, &Value::Null).to_string().contains("Demasiadas"));
        assert_eq!(explain(400, &json!({"error": "Mal"})).to_string(), "Mal");
        assert_eq!(explain(401, &Value::Null).to_string(), "La API key no es válida. Revisa la clave en Ajustes.");
        assert!(ApiError::Net("dns error: failed to lookup address information".into()).to_string().contains("Internet"));
        assert!(ApiError::Net("connection reset".into()).to_string().contains("Se cortó"));
    }

    #[test]
    fn search_encodes_query_and_filters_results() {
        let (url, seen) = serve(|req| {
            if req.starts_with("GET /api/search/spotify?q=bad%20guy%20%26%20%C3%B1") {
                json_body(r#"{"results":[{"id":"a","title":"bad guy","artist":"Billie Eilish","album":"x","duration_ms":194000,"url":"https://open.spotify.com/track/2Fxmhks0bxGSBdJ92vM42m"},{"id":"b","title":"malo","url":"https://evil.example/track/1"},{"id":"c","title":"","url":"https://open.spotify.com/track/zzz"}]}"#)
            } else {
                (404, "application/json".into(), br#"{"error":"no"}"#.to_vec())
            }
        });
        let n = Netlify::new(&url, KEY).unwrap();
        let hits = n.search("bad guy & ñ").unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].title.as_str(), hits[0].artist.as_str(), hits[0].duration_ms), ("bad guy", "Billie Eilish", 194000));
        assert!(n.search("   ").is_err() && n.search(&"a".repeat(101)).is_err());
        assert_eq!(seen.lock().unwrap().len(), 1, "las búsquedas inválidas ni salen");
        assert_eq!(url_encode("a b/ñ"), "a%20b%2F%C3%B1");
    }

    #[test]
    fn streams_file_to_disk_and_cleans_up_on_error() {
        let (url, _) = serve(|req| {
            if req.ends_with("index=0") {
                (200, "audio/mpeg".into(), vec![7u8; 300_000])
            } else {
                (404, "application/json".into(), br#"{"error":"nada"}"#.to_vec())
            }
        });
        let n = Netlify::new(&url, KEY).unwrap();
        let dir = std::env::temp_dir().join(format!("ds-dl-{}", std::process::id()));
        let dest = dir.join("a").join("c.mp3");
        assert_eq!(n.download_file("0123456789abcdef", 0, &dest, 1 << 20).unwrap(), 300_000);
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), 300_000);
        assert!(!dest.with_extension("part").exists());
        let big = dir.join("big.mp3");
        assert!(n.download_file("0123456789abcdef", 0, &big, 1000).is_err(), "pasa del tope");
        assert!(!big.exists() && !big.with_extension("part").exists());
        assert!(n.download_file("0123456789abcdef", 5, &dir.join("x.mp3"), 1 << 20).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Archivo de 2,5 MiB servido por trozos; el 2.º trozo falla dos veces antes de salir bien.
    #[test]
    fn download_resumes_by_slices_and_retries_a_failing_slice() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        let data: Vec<u8> = (0..2_621_440u32).map(|i| (i % 251) as u8).collect();
        let (served, fails) = (data.clone(), Arc::new(AtomicU32::new(0)));
        let f2 = fails.clone();
        let url = super::mock::serve_raw(move |head| {
            let range = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_string)).unwrap_or_default();
            let (a, b) = range.trim().split_once('-').unwrap_or(("0", "0"));
            let (a, b): (usize, usize) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
            if a == 1_048_576 && f2.fetch_add(1, Ordering::SeqCst) < 2 {
                return (502, vec![], b"mala puerta".to_vec());
            }
            let end = (b + 1).min(served.len());
            (206, vec![("Content-Range".into(), format!("bytes {a}-{}/{}", end - 1, served.len()))], served[a..end].to_vec())
        });
        let mut n = Netlify::new(&url, KEY).unwrap();
        n.retry_pause = Duration::from_millis(5);
        let dir = std::env::temp_dir().join(format!("ds-range-{}", std::process::id()));
        let dest = dir.join("r.mp3");
        assert_eq!(n.download_file("0123456789abcdef", 0, &dest, 10 << 20).unwrap(), data.len() as u64);
        assert_eq!(std::fs::read(&dest).unwrap(), data, "el archivo queda idéntico");
        assert_eq!(fails.load(Ordering::SeqCst), 3, "el trozo fallido se repitió hasta salir bien");
        assert!(!dest.with_extension("part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_gives_up_after_repeated_failures_and_cleans_up() {
        let url = super::mock::serve_raw(|_| (502, vec![], b"x".to_vec()));
        let mut n = Netlify::new(&url, KEY).unwrap();
        n.retry_pause = Duration::from_millis(1);
        let dir = std::env::temp_dir().join(format!("ds-range-fail-{}", std::process::id()));
        let dest = dir.join("r.mp3");
        assert!(n.download_file("0123456789abcdef", 0, &dest, 1 << 20).is_err());
        assert!(!dest.exists() && !dest.with_extension("part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_range_is_parsed() {
        assert_eq!(parse_content_range("bytes 0-1048575/3400000"), Some((0, 3400000)));
        assert_eq!(parse_content_range("bytes 5-9/10"), Some((5, 10)));
        assert_eq!(parse_content_range("items 0-1/2"), None);
        assert_eq!(parse_content_range("bytes */10"), None);
    }

    #[test]
    fn local_client_sends_token() {
        let (url, seen) = serve(|req| match req {
            "GET /local/status" => json_body(r#"{"phase":"online","active":2}"#),
            "POST /local/shutdown" => (202, "application/json".into(), b"{}".to_vec()),
            _ => (403, "application/json".into(), br#"{"error":"no"}"#.to_vec()),
        });
        let port: u16 = url.rsplit(':').next().unwrap().parse().unwrap();
        let l = Local::new(port, "tok");
        assert_eq!(l.status().unwrap().active, 2);
        l.shutdown().unwrap();
        assert!(seen.lock().unwrap().iter().all(|s| s.headers.to_ascii_lowercase().contains("x-local-token: tok")));
        assert!(Local::new(1, "x").status().is_err());
    }
}
