use crate::core::queue::Queue;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub eq: [f32; 5],
    pub folders: Vec<String>,
    pub online_lyrics: bool,
    /// Buscar en Internet la carátula de las canciones que no la traen.
    pub online_covers: bool,
    pub netease: bool,
    pub lyrica_url: String,
    /// Clave gratuita de AcoustID para reconocer canciones por su sonido.
    pub acoustid_key: String,
    pub karaoke: bool,
    pub gpu: bool,
    pub animations: bool,
    pub close_to_tray: bool,
    pub auto_update: bool,
    pub devbuilds: bool,
    pub skipped_version: String,
    pub accent_from_cover: bool,
    /// 0 = como viene, 1 = título, 2 = artista, 3 = recientes, 4 = más escuchadas.
    pub sort_mode: u8,
    /// Tamaño de la letra: 0 = normal, 1 = grande, 2 = enorme.
    pub lyric_size: u8,
    /// Android: saltar los silencios de las canciones.
    pub skip_silence: bool,
    /// Archivo cookies.txt opcional para importar de YouTube cuando pide iniciar sesión.
    pub import_cookies: String,
    /// Servidor de descargas: dirección de Netlify y las tres claves (se guardan solo en este ordenador).
    pub ds_netlify_url: String,
    pub ds_api_key: String,
    pub ds_bridge_secret: String,
    pub ds_register_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.85,
            eq: [0.0; 5],
            folders: Vec::new(),
            online_lyrics: true,
            online_covers: true,
            netease: true,
            lyrica_url: String::new(),
            acoustid_key: String::new(),
            karaoke: false,
            gpu: false,
            animations: true,
            close_to_tray: true,
            auto_update: true,
            devbuilds: false,
            skipped_version: String::new(),
            accent_from_cover: true,
            sort_mode: 0,
            lyric_size: 0,
            skip_silence: false,
            import_cookies: String::new(),
            ds_netlify_url: String::new(),
            ds_api_key: String::new(),
            ds_bridge_secret: String::new(),
            ds_register_key: String::new(),
        }
    }
}

impl Settings {
    /// Un archivo editado a mano o dañado no debe dejar valores imposibles.
    pub fn sanitized(mut self) -> Self {
        let d = Settings::default();
        self.sort_mode = self.sort_mode.min(4);
        self.lyric_size = self.lyric_size.min(2);
        self.import_cookies = self.import_cookies.trim().trim_matches('"').to_string();
        for f in [&mut self.ds_netlify_url, &mut self.ds_api_key, &mut self.ds_bridge_secret, &mut self.ds_register_key] {
            *f = f.trim().trim_matches('"').to_string();
        }
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, 1.0) } else { d.volume };
        for g in &mut self.eq {
            *g = if g.is_finite() { g.clamp(-12.0, 12.0) } else { 0.0 };
        }
        self
    }
}

/// Lista de canciones hecha por la persona; guarda la clave de cada canción, no su ruta.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub name: String,
    pub keys: Vec<String>,
}

/// Lo que se recupera al volver a abrir la app.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub queue: Queue,
    pub position: f64,
    pub favorites: Vec<String>,
    pub playlists: Vec<Playlist>,
    /// Veces que se ha escuchado cada canción (por su clave); sirve para ordenar por «Más escuchadas».
    pub plays: std::collections::HashMap<String, u32>,
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = std::fs::read(path) else { return T::default() };
    match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            // El archivo existe pero no se entiende: se guarda una copia antes de que el próximo guardado
            // lo pise con los valores por defecto (así no se pierden ajustes, claves ni listas).
            if !bytes.is_empty() {
                let bad = path.with_extension("json.bad");
                if !bad.exists() {
                    let _ = std::fs::write(bad, &bytes);
                }
            }
            T::default()
        }
    }
}

/// Los ajustes guardan las claves del servidor de descargas: en Linux/Android solo las lee su dueño.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

/// Escritura atómica: un corte de luz no deja el archivo a medias.
pub fn save<T: Serialize>(path: &Path, value: &T) {
    let tmp = path.with_extension("tmp");
    if let Ok(json) = serde_json::to_vec(value) {
        if write_private(&tmp, &json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ikm-set-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn el_tamano_de_la_letra_tiene_un_valor_por_defecto_y_no_se_sale_de_rango() {
        let old: Settings = serde_json::from_str(r#"{"volume":0.5}"#).unwrap();
        assert_eq!(old.lyric_size, 0);
        let crazy = Settings { lyric_size: 200, ..Default::default() }.sanitized();
        assert_eq!(crazy.lyric_size, 2);
    }

    #[test]
    fn roundtrip_and_partial_files() {
        let d = dir("rt");
        let path = d.join("ajustes.json");
        let s = Settings { volume: 0.3, folders: vec!["/musica".into()], ..Default::default() };
        save(&path, &s);
        assert!(!path.with_extension("tmp").exists());
        let back: Settings = load(&path);
        assert_eq!((back.volume, back.folders), (0.3, vec!["/musica".to_string()]));

        // Un archivo de una versión anterior (faltan campos) completa con los valores por defecto.
        std::fs::write(&path, br#"{"volume":0.5}"#).unwrap();
        let old: Settings = load(&path);
        assert_eq!(old.volume, 0.5);
        assert!(old.online_lyrics && old.animations);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn saved_files_are_private_to_the_owner() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("perm");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        save(&p, &Settings::default());
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupt_files_fall_back_to_defaults() {
        let d = dir("bad");
        let path = d.join("ajustes.json");
        for junk in [&b""[..], b"{", b"\xff\xfe", b"[1,2,3]", b"null"] {
            std::fs::write(&path, junk).unwrap();
            let s: Settings = load(&path);
            assert_eq!(s.volume, Settings::default().volume);
        }
        // Se conserva una copia del archivo ilegible (la primera, la que tenía los datos del usuario).
        assert_eq!(std::fs::read(d.join("ajustes.json.bad")).unwrap(), b"{");
        let none: Session = load(&d.join("no-existe.json"));
        assert!(none.queue.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sanitize_clamps_impossible_values() {
        let s = Settings { volume: 7.0, eq: [99.0, -99.0, f32::NAN, 3.0, f32::INFINITY], ..Default::default() }.sanitized();
        assert_eq!(s.volume, 1.0);
        assert_eq!(s.eq, [12.0, -12.0, 0.0, 3.0, 0.0]);
        assert_eq!(Settings { volume: f32::NAN, ..Default::default() }.sanitized().volume, 0.85);
    }

    #[test]
    fn una_sesion_antigua_sin_escuchas_se_sigue_leyendo() {
        let s: Session = serde_json::from_str(r#"{"position": 3.5, "favorites": ["a"]}"#).unwrap();
        assert!(s.plays.is_empty());
        assert_eq!(s.favorites, vec!["a".to_string()]);
        let mut s = s;
        s.plays.insert("clave".into(), 3);
        let back: Session = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.plays["clave"], 3);
    }

    #[test]
    fn el_orden_mas_escuchadas_es_valido_y_uno_imposible_se_corrige() {
        let ok = Settings { sort_mode: 4, ..Settings::default() }.sanitized();
        assert_eq!(ok.sort_mode, 4);
        let mal = Settings { sort_mode: 99, ..Settings::default() }.sanitized();
        assert_eq!(mal.sort_mode, 4);
    }
}
