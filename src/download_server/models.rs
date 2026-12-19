//! Tipos que viajan entre la app, el puente local y la API de Netlify.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Tunnel {
    pub state: String,
    pub url: String,
}

/// Estado del puente local (`GET /local/status`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct LocalStatus {
    pub phase: String,
    /// Qué está haciendo el puente mientras arranca.
    pub step: String,
    pub error: String,
    pub port: u16,
    pub tunnel: Tunnel,
    pub tools: BTreeMap<String, String>,
    pub active: u32,
    pub pending: u32,
    pub uptime_s: u64,
    pub public_url: String,
    pub registered: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct FileView {
    pub index: u32,
    pub name: String,
    /// Ruta relativa a la carpeta del trabajo (con «/»).
    pub rel: String,
    pub size: u64,
}

pub const QUEUED: &str = "QUEUED";
pub const PROCESSING: &str = "PROCESSING";
pub const COMPLETED: &str = "COMPLETED";
pub const FAILED: &str = "FAILED";
pub const CANCELLED: &str = "CANCELLED";

/// Un trabajo de descarga, tal y como lo cuenta la API.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct JobView {
    pub id: String,
    pub engine: String,
    pub url: String,
    pub status: String,
    pub progress: u32,
    pub name: String,
    pub processed: u32,
    pub pending: u32,
    pub total: u32,
    pub path: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error: Option<String>,
    pub files: Vec<FileView>,
}

impl JobView {
    pub fn finished(&self) -> bool {
        matches!(self.status.as_str(), COMPLETED | FAILED | CANCELLED)
    }
}

/// Ajustes del servidor de descargas (se guardan con el resto de ajustes de la app).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Credentials {
    /// Dirección de tu sitio en Netlify, por ejemplo https://mi-sitio.netlify.app
    pub netlify_url: String,
    /// Clave que protege tu API (una de `API_KEYS` en Netlify).
    pub api_key: String,
    /// Secreto compartido entre Netlify y el puente (`BRIDGE_SECRET`).
    pub bridge_secret: String,
    /// Clave con la que el PC se anuncia en Netlify (`REGISTER_KEY`).
    pub register_key: String,
}

impl Credentials {
    /// Lo que falta por rellenar, en palabras de la interfaz.
    pub fn problems(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if normalize_base(&self.netlify_url).is_none() {
            out.push("la dirección de Netlify (https://…)");
        }
        if self.api_key.trim().len() < 24 {
            out.push("la API key (mínimo 24 caracteres)");
        }
        if self.bridge_secret.trim().len() < 24 {
            out.push("el secreto del puente (mínimo 24 caracteres)");
        }
        if self.register_key.trim().len() < 24 {
            out.push("la clave de registro (mínimo 24 caracteres)");
        }
        out
    }
}

/// Dirección base limpia: https obligatorio (http solo para localhost, usado por las pruebas).
pub fn normalize_base(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    let host = match (u.strip_prefix("https://"), u.strip_prefix("http://")) {
        (Some(h), _) => h,
        (None, Some(h)) if h.starts_with("127.0.0.1:") => h,
        _ => return None,
    };
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    ok.then(|| u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_rules() {
        assert_eq!(normalize_base(" https://a-b.netlify.app/ ").as_deref(), Some("https://a-b.netlify.app"));
        assert_eq!(normalize_base("http://127.0.0.1:8080").as_deref(), Some("http://127.0.0.1:8080"));
        for bad in ["", "http://a.netlify.app", "ftp://x.com", "https://", "https://a b.com", "https://a.com/ruta"] {
            assert!(normalize_base(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn parses_bridge_status_and_job() {
        let s: LocalStatus = serde_json::from_str(r#"{"phase":"online","port":5,"tunnel":{"state":"up","url":"https://x.trycloudflare.com"},"tools":{"spotdl":"ok"},"active":1,"pending":2,"uptime_s":9,"extra":1}"#).unwrap();
        assert_eq!((s.phase.as_str(), s.active, s.pending, s.tools["spotdl"].as_str()), ("online", 1, 2, "ok"));
        let j: JobView = serde_json::from_str(r#"{"id":"a","status":"COMPLETED","progress":100,"error":null,"files":[{"index":0,"name":"a.mp3","rel":"x/a.mp3","size":3}]}"#).unwrap();
        assert!(j.finished());
        assert_eq!(j.files[0].rel, "x/a.mp3");
    }

    #[test]
    fn credentials_report_what_is_missing() {
        assert_eq!(Credentials::default().problems().len(), 4);
        let c = Credentials { netlify_url: "https://x.netlify.app".into(), api_key: "k".repeat(24), bridge_secret: "s".repeat(24), register_key: "r".repeat(24) };
        assert!(c.problems().is_empty());
    }
}
