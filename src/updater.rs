//! Actualizador propio a partir de las releases de GitHub.

use crate::core::version::is_newer;
use crate::http::get_json;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const CURRENT: &str = match option_env!("IKM_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

const API: &str = "https://api.github.com/repos/IkerPlays/Iker-s-Music-Player/releases";
const ALLOWED: &str = "https://github.com/IkerPlays/Iker-s-Music-Player/releases/download/";

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub devbuild: bool,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

fn asset_suffix() -> &'static str {
    if cfg!(target_os = "android") {
        "-android.apk"
    } else if cfg!(windows) {
        "-windows-setup.exe"
    } else {
        "-linux-x86_64.AppImage"
    }
}

/// Canal estable: solo la última release normal. Con devbuilds: la más nueva de todas.
pub fn check(devbuilds: bool) -> Result<Option<Update>, String> {
    let releases: Vec<Release> = if devbuilds {
        get_json(API, &[("per_page", "20")], None).map_err(|e| e.to_string())?
    } else {
        match get_json(&format!("{API}/latest"), &[], None) {
            Ok(r) => vec![r],
            Err(ureq::Error::StatusCode(404)) => Vec::new(),
            Err(e) => return Err(e.to_string()),
        }
    };
    select(releases, CURRENT, asset_suffix())
}

/// Elige la actualización: la más nueva de las releases dadas que supere a `current`.
fn select(releases: Vec<Release>, current: &str, suffix: &str) -> Result<Option<Update>, String> {
    let newest = releases
        .into_iter()
        .filter(|r| r.assets.iter().any(|a| a.name.ends_with(suffix)))
        .reduce(|best, r| if is_newer(&r.tag_name, &best.tag_name) { r } else { best });
    let Some(r) = newest.filter(|r| is_newer(&r.tag_name, current)) else { return Ok(None) };
    let Some(a) = r.assets.into_iter().find(|a| a.name.ends_with(suffix)) else {
        return Ok(None);
    };
    let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_string();
    // Sin huella no se instala nada.
    if sha256.len() != 64 || !a.browser_download_url.starts_with(ALLOWED) {
        return Err("La release no trae una huella verificable".into());
    }
    Ok(Some(Update {
        version: r.tag_name.trim_start_matches('v').to_string(),
        notes: r.body.unwrap_or_default(),
        url: a.browser_download_url,
        name: a.name,
        size: a.size,
        sha256,
        devbuild: r.prerelease,
    }))
}

fn file_hash(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        match f.read(&mut buf).ok()? {
            0 => break,
            n => hash.update(&buf[..n]),
        }
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Descarga a `dir` (o reutiliza la descarga anterior) y verifica la huella.
pub fn download(u: &Update, dir: &Path, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = Path::new(&u.name).file_name().ok_or("nombre no válido")?;
    let target = dir.join(name);
    if file_hash(&target).as_deref() == Some(&u.sha256) {
        progress(1.0);
        return Ok(target);
    }
    let part = target.with_extension("part");
    // Sin límite una conexión colgada dejaría la descarga eternamente a medias.
    let mut res = crate::http::agent()
        .get(&u.url)
        .config()
        .timeout_global(Some(std::time::Duration::from_secs(30 * 60)))
        .build()
        .call()
        .map_err(|e| e.to_string())?;
    let mut reader = res.body_mut().with_config().limit(400 * 1024 * 1024).reader();
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut buf = vec![0; 64 * 1024];
    let (mut done, mut shown) = (0u64, -1i64);
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        let pct = (done * 100 / u.size.max(1)) as i64;
        if pct != shown {
            shown = pct;
            progress((pct as f32 / 100.0).min(1.0));
        }
    }
    drop(out);
    if file_hash(&part).as_deref() != Some(&u.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err("La descarga está dañada".into());
    }
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Lanza la instalación. Si devuelve `Ok(true)` la app debe cerrarse.
#[cfg(not(target_os = "android"))]
pub fn install(file: &Path, reopen: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        // Instalador NSIS en modo silencioso.
        std::process::Command::new(file)
            .args(if reopen { &["/S", "/RUN"][..] } else { &["/S"][..] })
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let current = std::env::var_os("APPIMAGE").ok_or("Actualiza descargando el nuevo AppImage")?;
        let staged = Path::new(&current).with_extension("new");
        std::fs::copy(file, &staged).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        std::fs::rename(&staged, &current).map_err(|e| e.to_string())?;
        if reopen {
            std::process::Command::new(&current).spawn().map_err(|e| e.to_string())?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUFFIX: &str = "-linux-x86_64.AppImage";

    fn release(tag: &str, pre: bool, with_asset: bool, digest: Option<&str>, host: &str) -> Release {
        let assets = if with_asset {
            vec![Asset {
                name: format!("IkersMusic-{tag}{SUFFIX}"),
                browser_download_url: format!("{host}v{tag}/IkersMusic-{tag}{SUFFIX}"),
                size: 10,
                digest: digest.map(str::to_string),
            }]
        } else {
            Vec::new()
        };
        Release { tag_name: format!("v{tag}"), prerelease: pre, body: None, assets }
    }

    fn good(tag: &str, pre: bool) -> Release {
        release(tag, pre, true, Some(&format!("sha256:{}", "a".repeat(64))), ALLOWED)
    }

    #[test]
    fn picks_the_newest_and_skips_what_is_not_newer() {
        let found = select(vec![good("1.0.0", false), good("1.2.0", false), good("1.1.0", false)], "1.0.0", SUFFIX);
        assert_eq!(found.unwrap().unwrap().version, "1.2.0");
        assert!(select(vec![good("1.0.0", false)], "1.0.0", SUFFIX).unwrap().is_none());
        assert!(select(vec![good("1.0.0", false)], "1.1.0-dev.2", SUFFIX).unwrap().is_none());
    }

    #[test]
    fn devbuilds_order_and_flag() {
        let list = vec![good("1.1.0-dev.1", true), good("1.1.0-dev.3", true), good("1.0.5", false)];
        let u = select(list, "1.0.5", SUFFIX).unwrap().unwrap();
        assert_eq!((u.version.as_str(), u.devbuild), ("1.1.0-dev.3", true));
        // La estable posterior supera a sus devbuilds.
        let list = vec![good("1.1.0-dev.3", true), good("1.1.0", false)];
        assert_eq!(select(list, "1.0.5", SUFFIX).unwrap().unwrap().version, "1.1.0");
    }

    #[test]
    fn ignores_releases_without_our_file() {
        let list = vec![release("2.0.0", false, false, None, ALLOWED), good("1.1.0", false)];
        assert_eq!(select(list, "1.0.0", SUFFIX).unwrap().unwrap().version, "1.1.0");
    }

    #[test]
    fn refuses_unverifiable_or_foreign_downloads() {
        assert!(select(vec![release("1.1.0", false, true, None, ALLOWED)], "1.0.0", SUFFIX).is_err());
        assert!(select(vec![release("1.1.0", false, true, Some("sha256:abc"), ALLOWED)], "1.0.0", SUFFIX).is_err());
        let evil = release("1.1.0", false, true, Some(&format!("sha256:{}", "b".repeat(64))), "https://evil.example/");
        assert!(select(vec![evil], "1.0.0", SUFFIX).is_err());
    }

    /// Servidor mínimo que responde siempre con `body`; cuenta las peticiones.
    fn serve(body: Vec<u8>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/IkersMusic-9.9.9-linux-x86_64.AppImage", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let _ = conn.read(&mut buf);
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = conn.write_all(head.as_bytes());
                let _ = conn.write_all(&body);
            }
        });
        (url, hits)
    }

    fn hash(data: &[u8]) -> String {
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn update(url: String, sha256: String, size: u64) -> Update {
        Update {
            version: "9.9.9".into(),
            notes: String::new(),
            url,
            name: "IkersMusic-9.9.9-linux-x86_64.AppImage".into(),
            size,
            sha256,
            devbuild: false,
        }
    }

    #[test]
    fn download_verifies_and_reuses() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let dir = std::env::temp_dir().join(format!("ikm-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let (url, hits) = serve(data.clone());
        let ok = update(url.clone(), hash(&data), data.len() as u64);
        let mut last = 0.0;
        let file = download(&ok, &dir, |p| last = p).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), data);
        assert_eq!(last, 1.0);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Ya descargado y correcto: no vuelve a pedirlo.
        download(&ok, &dir, |_| {}).unwrap();
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Huella distinta (archivo manipulado): error y no se queda nada.
        let _ = std::fs::remove_dir_all(&dir);
        let bad = update(url, hash(b"otra cosa"), data.len() as u64);
        assert!(download(&bad, &dir, |_| {}).is_err());
        assert!(!dir.join(&bad.name).exists());
        assert!(!dir.join(&bad.name).with_extension("part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
