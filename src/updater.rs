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
    let newest = releases
        .into_iter()
        .filter(|r| r.assets.iter().any(|a| a.name.ends_with(asset_suffix())))
        .reduce(|best, r| if is_newer(&r.tag_name, &best.tag_name) { r } else { best });
    let Some(r) = newest.filter(|r| is_newer(&r.tag_name, CURRENT)) else { return Ok(None) };
    let Some(a) = r.assets.into_iter().find(|a| a.name.ends_with(asset_suffix())) else {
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
    let mut res = crate::http::agent().get(&u.url).call().map_err(|e| e.to_string())?;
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
