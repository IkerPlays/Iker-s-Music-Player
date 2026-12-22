//! Importar playlists de Spotify (con spotDL) y de YouTube Music (con Yubal).
//!
//! Solo en PC. Las herramientas (spotDL, Yubal, ffmpeg y deno) van en un «paquete de importación»
//! que compila el CI desde los repositorios oficiales y la app descarga una sola vez, comprobando su SHA-256.
//! Aquí no se usa ningún shell: los programas se lanzan con argumentos separados.

use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Versión del paquete; debe coincidir con `importer/VERSION` (el CI publica la release `importer-N`).
pub const PACK_TAG: &str = "importer-12";
const RELEASE_BASE: &str = "https://github.com/IkerPlays/Iker-s-Music-Player/releases/download/";
const EXE: &str = if cfg!(windows) { ".exe" } else { "" };
const TOOLS: [&str; 7] = ["spotdl", "yubal", "ffmpeg", "deno", "ikers-bridge", "cloudflared", "spotsearch"];
const AUDIO: &str = "mp3";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Spotify,
    YtMusic,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Spotify => "Spotify",
            Source::YtMusic => "YouTube Music",
        }
    }
}

// ───────────────────────────── Direcciones ─────────────────────────────

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

fn valid_id(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Reconoce la dirección y la deja limpia (sin parámetros de seguimiento).
pub fn detect(input: &str) -> Result<(Source, String), String> {
    let text = input.trim();
    let bad = || "Pega la dirección de una playlist, álbum o canción de Spotify o de YouTube Music.".to_string();
    if text.is_empty() || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    // spotify:playlist:ID
    if let Some(rest) = text.strip_prefix("spotify:") {
        let mut it = rest.split(':');
        return match (it.next(), it.next(), it.next()) {
            (Some(kind @ ("playlist" | "album" | "track")), Some(id), None) if valid_id(id, 22, 22) => {
                Ok((Source::Spotify, format!("https://open.spotify.com/{kind}/{id}")))
            }
            _ => Err(bad()),
        };
    }
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).ok_or_else(bad)?;
    let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let query = query.split('#').next().unwrap_or("");
    let path = path.split('#').next().unwrap_or("").trim_end_matches('/');

    if host == "open.spotify.com" {
        let mut parts: Vec<&str> = path.split('/').collect();
        // Algunas direcciones traen un prefijo de idioma: /intl-es/playlist/ID
        if parts.first().is_some_and(|p| p.starts_with("intl-")) {
            parts.remove(0);
        }
        return match parts.as_slice() {
            [kind @ ("playlist" | "album" | "track"), id] if valid_id(id, 22, 22) => {
                Ok((Source::Spotify, format!("https://open.spotify.com/{kind}/{id}")))
            }
            _ => Err(bad()),
        };
    }
    if host == "youtu.be" {
        // Enlace corto: youtu.be/ID (a veces con ?list=…)
        let video = path.split('/').next().filter(|v| valid_id(v, 11, 11)).ok_or_else(bad)?;
        return match query_param(query, "list").filter(|l| valid_id(l, 10, 64) && !l.starts_with("RD")) {
            Some(list) => Ok((Source::YtMusic, format!("https://music.youtube.com/playlist?list={list}"))),
            None => Ok((Source::YtMusic, format!("https://music.youtube.com/watch?v={video}"))),
        };
    }
    if matches!(host.as_str(), "music.youtube.com" | "www.youtube.com" | "youtube.com" | "m.youtube.com") {
        let list = query_param(query, "list").filter(|l| valid_id(l, 10, 64));
        let video = query_param(query, "v").filter(|v| valid_id(v, 11, 11));
        return match path {
            // Las listas «Mix» (RD…) son radios infinitas, no playlists.
            "playlist" | "watch" if list.is_some_and(|l| !l.starts_with("RD")) => {
                Ok((Source::YtMusic, format!("https://music.youtube.com/playlist?list={}", list.unwrap_or_default())))
            }
            "watch" if video.is_some() => {
                Ok((Source::YtMusic, format!("https://music.youtube.com/watch?v={}", video.unwrap_or_default())))
            }
            _ => Err(bad()),
        };
    }
    Err(bad())
}

// ───────────────────────────── Herramientas ─────────────────────────────

pub struct Tools {
    root: PathBuf,
    dir: PathBuf,
}

impl Tools {
    pub fn new(data: &Path) -> Self {
        let root = data.join("herramientas");
        Tools { dir: root.join(PACK_TAG), root }
    }

    /// Nombre del paquete para este sistema; `None` si no hay paquete (por ejemplo, Android).
    pub fn platform() -> Option<&'static str> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some("windows-x86_64"),
            ("linux", "x86_64") => Some("linux-x86_64"),
            _ => None,
        }
    }

    /// Carpeta con las herramientas ya instaladas.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn exe(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}{EXE}"))
    }

    pub fn ready(&self) -> bool {
        self.dir.join(".ok").exists() && TOOLS.iter().all(|t| self.exe(t).exists())
    }

    pub fn remove(&self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }

    /// Descarga, verifica y descomprime el paquete. `progress` recibe de 0 a 1.
    pub fn install(&self, progress: &mut dyn FnMut(f32)) -> Result<(), String> {
        let plat = Self::platform().ok_or("Este sistema no está soportado todavía.")?;
        let url = format!("{RELEASE_BASE}{PACK_TAG}/IkersMusic-importer-{plat}.zip");
        let want = fetch_text(&format!("{url}.sha256"))?;
        let want = want.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if want.len() != 64 || !want.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("No se pudo leer la suma de comprobación del paquete.".into());
        }

        let _ = std::fs::remove_dir_all(&self.root);
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let part = self.root.join("paquete.zip.part");
        let result = self.download(&url, &part, &want, progress).and_then(|()| self.unpack(&part));
        let _ = std::fs::remove_file(&part);
        if let Err(e) = result {
            let _ = std::fs::remove_dir_all(&self.root);
            return Err(e);
        }
        std::fs::write(self.dir.join(".ok"), PACK_TAG).map_err(|e| e.to_string())?;
        progress(1.0);
        Ok(())
    }

    fn download(&self, url: &str, part: &Path, want: &str, progress: &mut dyn FnMut(f32)) -> Result<(), String> {
        let agent = crate::http::agent();
        let req = agent.get(url).config().timeout_global(Some(Duration::from_secs(3600))).build();
        let mut resp = req.call().map_err(|e| format!("No se pudo descargar el paquete: {e}"))?;
        let total = resp.body().content_length().unwrap_or(0);
        let mut reader = resp.body_mut().as_reader();
        let mut file = std::fs::File::create(part).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let (mut buf, mut done, mut last) = (vec![0u8; 64 * 1024], 0u64, 0.0f32);
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("Se cortó la descarga: {e}"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            if total > 0 {
                let p = (done as f32 / total as f32).min(1.0) * 0.9;
                if p - last >= 0.01 {
                    last = p;
                    progress(p);
                }
            }
        }
        file.flush().map_err(|e| e.to_string())?;
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != want {
            return Err("El paquete descargado no coincide con su suma de comprobación.".into());
        }
        Ok(())
    }

    fn unpack(&self, zip_path: &Path) -> Result<(), String> {
        let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Paquete dañado: {e}"))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            // Solo archivos sueltos y con nombre sencillo.
            let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
            if entry.is_dir() || name.contains('/') || name.contains('\\') || name.starts_with('.') || name.is_empty() {
                continue;
            }
            let target = self.dir.join(&name);
            let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
            }
        }
        for t in TOOLS {
            if !self.exe(t).exists() {
                return Err(format!("Al paquete le falta «{t}»."));
            }
        }
        Ok(())
    }
}

fn fetch_text(url: &str) -> Result<String, String> {
    let req = crate::http::agent().get(url).config().timeout_global(Some(Duration::from_secs(30))).build();
    req.call()
        .map_err(|e| format!("No se pudo conectar con GitHub: {e}"))?
        .body_mut()
        .with_config()
        .limit(4096)
        .read_to_string()
        .map_err(|e| e.to_string())
}

// ───────────────────────────── Ejecución ─────────────────────────────

#[derive(Debug)]
pub enum Update {
    Status(String),
    Progress { done: usize, total: usize },
    Log(String),
}

#[derive(Debug, Clone)]
pub struct Imported {
    pub name: String,
    pub files: Vec<PathBuf>,
    pub total: usize,
}

pub struct Request {
    pub source: Source,
    pub url: String,
    /// cookies.txt opcional (YouTube a veces exige iniciar sesión).
    pub cookies: Option<PathBuf>,
    /// Carpeta donde se guardan las importaciones.
    pub out_root: PathBuf,
}

/// Quita secuencias de color (ESC [ … letra) de la salida de los programas.
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Nombre válido como carpeta en cualquier sistema.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*{}".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().chars().take(80).collect::<String>();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "Importada".into()
    } else {
        cleaned
    }
}

struct Finished {
    code: i32,
    out: String,
    tail: Vec<String>,
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        let _ = c.status();
    }
    #[cfg(unix)]
    {
        // El proceso va en su propio grupo: se mata el grupo entero (el ejecutable empaquetado y sus hijos).
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

fn command(tools: &Tools, exe: &str, cwd: &Path) -> Command {
    let mut c = Command::new(tools.exe(exe));
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Las herramientas se buscan entre ellas (ffmpeg y deno los usa yt-dlp).
    let sep = if cfg!(windows) { ";" } else { ":" };
    let old = std::env::var("PATH").unwrap_or_default();
    c.env("PATH", format!("{}{sep}{old}", tools.dir.display()));
    c.env("NO_COLOR", "1").env("TERM", "dumb").env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
    c.env("COLUMNS", "200");
    // Dentro de un AppImage este valor rompe los ejecutables empaquetados con PyInstaller.
    match std::env::var("LD_LIBRARY_PATH_ORIG") {
        Ok(v) => c.env("LD_LIBRARY_PATH", v),
        Err(_) => c.env_remove("LD_LIBRARY_PATH"),
    };
    c.env_remove("LD_PRELOAD").env_remove("PYTHONHOME").env_remove("PYTHONPATH");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    c
}

/// Lanza el programa y espera. `tick` se llama cada medio segundo y devuelve un contador de avance:
/// si no cambia durante `idle`, se da por colgado. `cancel` lo detiene.
fn run_wait(
    mut cmd: Command,
    cancel: &AtomicBool,
    idle: Duration,
    total: usize,
    report: &mut dyn FnMut(Update),
    tick: &mut dyn FnMut() -> usize,
) -> Result<Finished, String> {
    let mut child = cmd.spawn().map_err(|e| format!("No se pudo iniciar la herramienta: {e}"))?;
    let pid = child.id();
    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let out: Arc<Mutex<String>> = Arc::default();
    let mut readers = Vec::new();
    for (is_out, stream) in [(true, child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>)), (false, child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>))] {
        let Some(mut stream) = stream else { continue };
        let (tail, out) = (tail.clone(), out.clone());
        readers.push(std::thread::spawn(move || {
            let (mut buf, mut line) = ([0u8; 4096], Vec::<u8>::new());
            let push = |bytes: &[u8]| {
                let text = String::from_utf8_lossy(bytes).to_string();
                if is_out {
                    if let Ok(mut o) = out.lock() {
                        if o.len() < 8 << 20 {
                            o.push_str(&text);
                            o.push('\n');
                        }
                    }
                }
                let clean = strip_ansi(&text);
                if !clean.is_empty() {
                    if let Ok(mut t) = tail.lock() {
                        t.push_back(clean);
                        if t.len() > 40 {
                            t.pop_front();
                        }
                    }
                }
            };
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !line.is_empty() {
                            push(&line);
                            line.clear();
                        }
                    } else {
                        line.push(b);
                    }
                }
            }
            if !line.is_empty() {
                push(&line);
            }
        }));
    }

    let (mut last_count, mut last_change, mut shown) = (usize::MAX, Instant::now(), String::new());
    let result = loop {
        std::thread::sleep(Duration::from_millis(400));
        if cancel.load(Ordering::Relaxed) {
            kill_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            break Err("Cancelado.".to_string());
        }
        let count = tick();
        if count != last_count {
            last_count = count;
            last_change = Instant::now();
            if total > 0 {
                report(Update::Progress { done: count.min(total), total });
            }
        } else if last_change.elapsed() > idle {
            kill_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            break Err("La herramienta se quedó sin avanzar y se detuvo.".to_string());
        }
        if let Some(line) = tail.lock().ok().and_then(|t| t.back().cloned()) {
            if line != shown {
                report(Update::Log(line.clone()));
                shown = line;
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.code().unwrap_or(-1)),
            Ok(None) => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    // Si se mató el proceso, algún hijo huérfano podría seguir con la tubería abierta: no se espera a los lectores.
    let code = result?;
    for r in readers {
        let _ = r.join();
    }
    let out = out.lock().map(|o| o.clone()).unwrap_or_default();
    let tail = tail.lock().map(|t| t.iter().cloned().collect()).unwrap_or_default();
    Ok(Finished { code, out, tail })
}

/// YouTube exige iniciar sesión (muy típico desde servidores o con muchas peticiones).
fn needs_login(f: &Finished) -> bool {
    f.tail.iter().chain(std::iter::once(&f.out)).any(|l| {
        let l = l.to_lowercase();
        l.contains("authentication required") || l.contains("sign in to confirm") || l.contains("not a bot") || l.contains("provide a cookies") || l.contains("cookies.txt")
    })
}

fn explain(f: &Finished, what: &str) -> String {
    if needs_login(f) {
        return "YouTube pide iniciar sesión para bajar este audio. Exporta tus cookies (extensión «Get cookies.txt LOCALLY») y pon la ruta del archivo en «Cookies de YouTube» de este panel. Mejor con una cuenta secundaria.".to_string();
    }
    let last: Vec<&str> = f.tail.iter().rev().take(3).map(String::as_str).collect::<Vec<_>>().into_iter().rev().collect();
    let hint = if last.is_empty() { String::new() } else { format!(" ({})", last.join(" · ")) };
    format!("{what}{hint}")
}

fn audio_files(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(d) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&d) else { continue };
        for e in read.flatten() {
            let p = e.path();
            if p.is_dir() {
                pending.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(AUDIO)) {
                let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                found.push((p, modified));
            }
        }
    }
    found
}

/// Número con el que empieza un nombre de archivo («012 - Artista - Título.mp3» → 12).
fn leading_number(path: &Path) -> u64 {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(u64::MAX)
}

pub fn run(tools: &Tools, req: &Request, cancel: &AtomicBool, report: &mut dyn FnMut(Update)) -> Result<Imported, String> {
    if !tools.ready() {
        return Err("Falta el paquete de importación: instálalo primero.".into());
    }
    std::fs::create_dir_all(&req.out_root).map_err(|e| format!("No se pudo crear la carpeta de destino: {e}"))?;
    match req.source {
        Source::Spotify => run_spotify(tools, req, cancel, report),
        Source::YtMusic => run_ytmusic(tools, req, cancel, report),
    }
}

#[derive(serde::Deserialize, Default)]
struct SpotSong {
    #[serde(default)]
    name: String,
    #[serde(default)]
    list_name: Option<String>,
}

fn run_spotify(tools: &Tools, req: &Request, cancel: &AtomicBool, report: &mut dyn FnMut(Update)) -> Result<Imported, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let list_file = std::env::temp_dir().join(format!("ikers-import-{}-{unique}.spotdl", std::process::id()));
    let _ = std::fs::remove_file(&list_file);
    let ffmpeg = tools.exe("ffmpeg");
    let ffmpeg = ffmpeg.to_string_lossy().to_string();

    report(Update::Status("Leyendo la lista de Spotify…".into()));
    let mut cmd = command(tools, "spotdl", &req.out_root);
    cmd.args(["save", &req.url, "--save-file"]).arg(&list_file).args(["--ffmpeg", &ffmpeg]);
    if let Some(c) = &req.cookies {
        cmd.arg("--cookie-file").arg(c);
    }
    let done = run_wait(cmd, cancel, Duration::from_secs(240), 0, report, &mut || 0)?;
    let songs: Vec<SpotSong> = std::fs::read_to_string(&list_file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    if songs.is_empty() {
        let _ = std::fs::remove_file(&list_file);
        return Err(explain(&done, "No se encontró ninguna canción. ¿La playlist es pública?"));
    }
    let total = songs.len();
    let name = songs[0].list_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| songs[0].name.clone());
    let name = if name.trim().is_empty() { "Spotify".to_string() } else { name };
    let dir = req.out_root.join(safe_name(&name));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    report(Update::Status(format!("Descargando «{name}» ({total} canciones)…")));
    report(Update::Progress { done: audio_files(&dir).len().min(total), total });
    let mut cmd = command(tools, "spotdl", &dir);
    cmd.arg("download").arg(&list_file).args([
        "--ffmpeg",
        &ffmpeg,
        "--format",
        AUDIO,
        "--bitrate",
        "192k",
        "--threads",
        "4",
        "--simple-tui",
        "--overwrite",
        "skip",
        "--output",
        "{list-position} - {artists} - {title}.{output-ext}",
    ]);
    if let Some(c) = &req.cookies {
        cmd.arg("--cookie-file").arg(c);
    }
    cmd.arg("--lyrics");
    let d2 = dir.clone();
    let result = run_wait(cmd, cancel, Duration::from_secs(600), total, report, &mut || audio_files(&d2).len());
    let _ = std::fs::remove_file(&list_file);
    let finished = result?;
    let mut files: Vec<PathBuf> = audio_files(&dir).into_iter().map(|(p, _)| p).collect();
    files.sort_by_key(|p| (leading_number(p), p.clone()));
    report(Update::Progress { done: files.len().min(total), total });
    if files.is_empty() {
        return Err(explain(&finished, "No se pudo descargar ninguna canción."));
    }
    Ok(Imported { name, files, total })
}

#[derive(serde::Deserialize, Default)]
struct YtTrack {
    #[serde(default)]
    title: String,
    #[serde(default)]
    album: String,
}

/// Lee el JSON de `yubal meta --json`, aunque haya líneas de registro antes.
fn parse_meta(out: &str) -> Vec<YtTrack> {
    let Some(start) = out.lines().position(|l| l.trim_start().starts_with('[')) else { return Vec::new() };
    let body: String = out.lines().skip(start).collect::<Vec<_>>().join("\n");
    serde_json::from_str(&body).unwrap_or_default()
}

fn run_ytmusic(tools: &Tools, req: &Request, cancel: &AtomicBool, report: &mut dyn FnMut(Update)) -> Result<Imported, String> {
    let base = req.out_root.join("YouTube Music");
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    report(Update::Status("Leyendo la lista de YouTube Music…".into()));
    let mut cmd = command(tools, "yubal", &base);
    cmd.args(["meta", &req.url, "--json"]);
    if let Some(c) = &req.cookies {
        cmd.arg("--cookies").arg(c);
    }
    let meta = run_wait(cmd, cancel, Duration::from_secs(240), 0, report, &mut || 0)?;
    let tracks = parse_meta(&meta.out);
    if meta.code != 0 || tracks.is_empty() {
        return Err(explain(&meta, "No se encontró ninguna canción. ¿La lista es pública o está como «no listada»?"));
    }
    let total = tracks.len();
    report(Update::Status(format!("Descargando {total} canciones…")));
    report(Update::Progress { done: 0, total });

    let started = std::time::SystemTime::now() - Duration::from_secs(2);
    let mut cmd = command(tools, "yubal", &base);
    cmd.args(["download", &req.url]).arg(&base).args(["--codec", AUDIO, "--no-replaygain"]);
    if let Some(c) = &req.cookies {
        cmd.arg("--cookies").arg(c);
    }
    let b2 = base.clone();
    let finished = run_wait(cmd, cancel, Duration::from_secs(600), total, report, &mut || {
        audio_files(&b2).iter().filter(|(_, m)| *m >= started).count()
    })?;
    if finished.code != 0 {
        return Err(explain(&finished, "Yubal terminó con un error."));
    }

    let fresh: Vec<(PathBuf, std::time::SystemTime)> = audio_files(&base).into_iter().filter(|(_, m)| *m >= started).collect();
    report(Update::Progress { done: fresh.len().min(total), total });

    // Para las playlists Yubal escribe un .m3u con el orden; para álbumes y canciones sueltas no.
    let m3u = newest_m3u(&base.join("_Playlists"), started);
    let (name, files) = match m3u {
        Some((name, list)) => (name, list),
        None => {
            let mut files: Vec<PathBuf> = fresh.into_iter().map(|(p, _)| p).collect();
            files.sort_by_key(|p| (p.parent().map(Path::to_path_buf), leading_number(p), p.clone()));
            let first = &tracks[0];
            let name = if total == 1 || first.album.trim().is_empty() { first.title.clone() } else { first.album.clone() };
            (name, files)
        }
    };
    if files.is_empty() {
        return Err(explain(&finished, "No se pudo descargar ninguna canción."));
    }
    Ok(Imported { name, files, total })
}

fn newest_m3u(dir: &Path, since: std::time::SystemTime) -> Option<(String, Vec<PathBuf>)> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("m3u") || x.eq_ignore_ascii_case("m3u8")) {
            continue;
        }
        let m = e.metadata().and_then(|m| m.modified()).ok()?;
        if m >= since && best.as_ref().is_none_or(|(t, _)| m > *t) {
            best = Some((m, p));
        }
    }
    let (_, path) = best?;
    let text = std::fs::read_to_string(&path).ok()?;
    let name = path.file_stem()?.to_string_lossy().to_string();
    Some((name, parse_m3u(&text, path.parent()?)))
}

/// Rutas de un .m3u (relativas a su carpeta), sin comentarios.
pub fn parse_m3u(text: &str, dir: &Path) -> Vec<PathBuf> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| normalize(&dir.join(l.replace('\\', "/"))))
        .filter(|p| p.exists())
        .collect()
}

/// Resuelve «..» y «.» sin tocar el disco (así no aparece el prefijo `\\?\` de Windows).
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Clave para comparar rutas entre lo descargado y lo que escaneó la biblioteca.
pub fn path_key(p: &str) -> String {
    let s = p.replace('\\', "/");
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "37i9dQZF1DXcBWIGoYBM5M";

    #[test]
    fn spotify_links() {
        let url = format!("https://open.spotify.com/playlist/{ID}");
        assert_eq!(detect(&format!("{url}?si=abc123")).unwrap(), (Source::Spotify, url.clone()));
        assert_eq!(detect(&format!("  https://open.spotify.com/intl-es/playlist/{ID}\n")).unwrap().1, url);
        assert_eq!(detect(&format!("spotify:playlist:{ID}")).unwrap().1, url);
        assert_eq!(detect(&format!("https://open.spotify.com/album/{ID}")).unwrap().0, Source::Spotify);
        assert!(detect("https://open.spotify.com/artist/37i9dQZF1DXcBWIGoYBM5M").is_err());
        assert!(detect("https://open.spotify.com/playlist/corto").is_err());
        assert!(detect(&format!("https://open.spotify.com.evil.com/playlist/{ID}")).is_err());
    }

    #[test]
    fn youtube_links() {
        let list = "PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf";
        let want = format!("https://music.youtube.com/playlist?list={list}");
        for u in [
            format!("https://music.youtube.com/playlist?list={list}"),
            format!("https://www.youtube.com/playlist?list={list}&si=xyz"),
            format!("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list={list}"),
        ] {
            assert_eq!(detect(&u).unwrap(), (Source::YtMusic, want.clone()), "{u}");
        }
        assert_eq!(detect("https://music.youtube.com/watch?v=dQw4w9WgXcQ").unwrap().1, "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(detect("https://youtu.be/dQw4w9WgXcQ?si=abc").unwrap().1, "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(detect(&format!("https://youtu.be/dQw4w9WgXcQ?list={list}")).unwrap().1, want);
        assert!(detect("https://youtu.be/corto").is_err());
        // Una radio «Mix» no es una playlist; sin vídeo no hay nada que importar.
        assert!(detect("https://music.youtube.com/playlist?list=RDCLAK5uy_abcdefghij").is_err());
        assert!(detect("https://music.youtube.com/channel/UC1234567890").is_err());
        assert!(detect("https://youtube.com.evil.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf").is_err());
    }

    #[test]
    fn rejects_garbage_and_injection() {
        for bad in ["", "hola", "ftp://open.spotify.com/playlist/x", "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M --output /etc", "-h", "file:///etc/passwd"] {
            assert!(detect(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(safe_name("Rock: lo mejor/2024?"), "Rock_ lo mejor_2024_");
        assert_eq!(safe_name("  ..  "), "Importada");
        assert_eq!(safe_name("{list-position}"), "_list-position_");
        assert!(safe_name(&"a".repeat(300)).len() <= 80);
    }

    #[test]
    fn leading_numbers_sort_playlist_order() {
        let mut v: Vec<PathBuf> = ["10 - B - x.mp3", "2 - A - y.mp3", "1 - C - z.mp3"].iter().map(PathBuf::from).collect();
        v.sort_by_key(|p| leading_number(p));
        assert_eq!(v[0], PathBuf::from("1 - C - z.mp3"));
        assert_eq!(v[2], PathBuf::from("10 - B - x.mp3"));
    }

    #[test]
    fn ansi_and_meta_with_log_lines() {
        assert_eq!(strip_ansi("\u{1b}[32mListo\u{1b}[0m  "), "Listo");
        let out = "INFO algo\n[\n {\"title\": \"A\", \"album\": \"B\", \"artists\": [\"x\"]},\n {\"title\": \"C\", \"album\": \"D\"}\n]\n";
        let t = parse_meta(out);
        assert_eq!((t.len(), t[0].title.as_str(), t[1].album.as_str()), (2, "A", "D"));
        assert!(parse_meta("sin json").is_empty());
    }

    #[test]
    fn m3u_follows_relative_paths() {
        let dir = std::env::temp_dir().join(format!("ikers-m3u-{}", std::process::id()));
        let album = dir.join("Artista").join("2020 - Disco");
        std::fs::create_dir_all(&album).unwrap();
        std::fs::create_dir_all(dir.join("_Playlists")).unwrap();
        std::fs::write(album.join("01 - Uno.mp3"), b"x").unwrap();
        std::fs::write(album.join("02 - Dos.mp3"), b"x").unwrap();
        let text = "#EXTM3U\n#EXTINF:1,x\n../Artista/2020 - Disco/02 - Dos.mp3\n../Artista/2020 - Disco/01 - Uno.mp3\n../no/existe.mp3\n";
        let list = parse_m3u(text, &dir.join("_Playlists"));
        assert_eq!(list.len(), 2);
        assert!(list[0].ends_with("02 - Dos.mp3") && list[1].ends_with("01 - Uno.mp3"));
        assert!(!list[0].to_string_lossy().contains(".."));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_keys_ignore_separators() {
        assert_eq!(path_key("a\\b/c.mp3"), path_key("a/b\\c.mp3"));
    }

    #[test]
    fn unpack_only_keeps_plain_files_from_the_pack() {
        use std::io::Write;
        let data = std::env::temp_dir().join(format!("ikers-unpack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let tools = Tools::new(&data);
        std::fs::create_dir_all(&tools.dir).unwrap();
        let zip_path = data.join("pack.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for t in TOOLS {
                w.start_file(format!("{t}{EXE}"), opts).unwrap();
                w.write_all(b"x").unwrap();
            }
            for evil in ["../fuera.txt", "sub/dentro.txt", ".oculto"] {
                w.start_file(evil, opts).unwrap();
                w.write_all(b"mal").unwrap();
            }
            w.finish().unwrap();
        }
        tools.unpack(&zip_path).unwrap();
        for t in TOOLS {
            assert!(tools.exe(t).exists(), "falta {t}");
        }
        assert!(!data.join("fuera.txt").exists() && !tools.dir.join("sub").exists() && !tools.dir.join(".oculto").exists());
        assert!(!data.join("herramientas").join("fuera.txt").exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn unsupported_pack_dir_is_not_ready() {
        let tools = Tools::new(Path::new("/no/existe"));
        assert!(!tools.ready());
    }

    #[cfg(unix)]
    mod fake {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn script(dir: &Path, name: &str, body: &str) {
            let p = dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn setup(tag: &str, spotdl_download: &str) -> (PathBuf, Tools) {
            let data = std::env::temp_dir().join(format!("ikers-fake-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&data);
            let tools = Tools::new(&data);
            std::fs::create_dir_all(&tools.dir).unwrap();
            script(
                &tools.dir,
                "spotdl",
                &format!(
                    r#"if [ "$1" = save ]; then echo '[{{"name":"A","list_name":"Mi: lista"}},{{"name":"B","list_name":"Mi: lista"}}]' > "$4"; echo guardado; else {spotdl_download}; fi"#
                ),
            );
            script(
                &tools.dir,
                "yubal",
                r#"if [ "$1" = meta ]; then echo 'INFO conectando'; echo '[{"title":"Uno","album":"Disco"},{"title":"Dos","album":"Disco"}]'; else
mkdir -p "$3/Art/2020 - Disco" "$3/_Playlists"; touch "$3/Art/2020 - Disco/01 - Uno.mp3" "$3/Art/2020 - Disco/02 - Dos.mp3"
printf '#EXTM3U\n../Art/2020 - Disco/02 - Dos.mp3\n../Art/2020 - Disco/01 - Uno.mp3\n' > "$3/_Playlists/Mi lista yt.m3u"; fi"#,
            );
            script(&tools.dir, "ffmpeg", "true");
            script(&tools.dir, "deno", "true");
            script(&tools.dir, "ikers-bridge", "true");
            script(&tools.dir, "cloudflared", "true");
            script(&tools.dir, "spotsearch", "true");
            std::fs::write(tools.dir.join(".ok"), "x").unwrap();
            assert!(tools.ready());
            (data, tools)
        }

        #[test]
        fn spotify_flow_orders_by_playlist_position() {
            let (data, tools) = setup("sp", r#"touch "2 - Y - B.mp3" "1 - X - A.mp3""#);
            let req = Request { cookies: None, source: Source::Spotify, url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(), out_root: data.join("out") };
            let mut seen = Vec::new();
            let r = run(&tools, &req, &AtomicBool::new(false), &mut |u| seen.push(format!("{u:?}"))).unwrap();
            assert_eq!((r.name.as_str(), r.total, r.files.len()), ("Mi: lista", 2, 2));
            assert!(r.files[0].ends_with("1 - X - A.mp3") && r.files[1].ends_with("2 - Y - B.mp3"));
            assert!(r.files[0].starts_with(data.join("out").join("Mi_ lista")));
            assert!(seen.iter().any(|l| l.contains("Progress")), "{seen:?}");
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn youtube_flow_uses_m3u_order() {
            let (data, tools) = setup("yt", "true");
            let req = Request { cookies: None, source: Source::YtMusic, url: "https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf".into(), out_root: data.join("out") };
            let r = run(&tools, &req, &AtomicBool::new(false), &mut |_| {}).unwrap();
            assert_eq!((r.name.as_str(), r.total, r.files.len()), ("Mi lista yt", 2, 2));
            assert!(r.files[0].ends_with("02 - Dos.mp3") && r.files[1].ends_with("01 - Uno.mp3"));
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn cancel_kills_the_whole_process_group() {
            let (data, tools) = setup("cancel", "sleep 60");
            let req = Request { cookies: None, source: Source::Spotify, url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(), out_root: data.join("out") };
            let cancel = Arc::new(AtomicBool::new(false));
            let c2 = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                c2.store(true, Ordering::Relaxed);
            });
            let t = Instant::now();
            let r = run(&tools, &req, &cancel, &mut |_| {});
            assert_eq!(r.unwrap_err(), "Cancelado.");
            assert!(t.elapsed() < Duration::from_secs(10), "tardó {:?}", t.elapsed());
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn youtube_login_wall_gets_a_clear_message() {
            let (data, tools) = setup("login", "echo 'AudioProviderError: Sign in to confirm you are not a bot' >&2");
            let req = Request { cookies: None, source: Source::Spotify, url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(), out_root: data.join("out") };
            let e = run(&tools, &req, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
            assert!(e.contains("cookies") && e.contains("iniciar sesión"), "{e}");
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn cookies_are_passed_to_both_tools() {
            let (data, tools) = setup("cookies", r#"echo "$@" > args.txt; touch "1 - X - A.mp3""#);
            let cookies = data.join("c.txt");
            std::fs::write(&cookies, "# Netscape").unwrap();
            let req = Request { cookies: Some(cookies.clone()), source: Source::Spotify, url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(), out_root: data.join("out") };
            run(&tools, &req, &AtomicBool::new(false), &mut |_| {}).unwrap();
            let args = std::fs::read_to_string(data.join("out").join("Mi_ lista").join("args.txt")).unwrap();
            assert!(args.contains("--cookie-file") && args.contains(&*cookies.to_string_lossy()), "{args}");
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn failure_is_explained() {
            let (data, tools) = setup("fail", "true");
            std::fs::write(tools.dir.join("spotdl"), "#!/bin/sh\necho 'Playlist privada' >&2\nexit 1\n").unwrap();
            let req = Request { cookies: None, source: Source::Spotify, url: "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M".into(), out_root: data.join("out") };
            let e = run(&tools, &req, &AtomicBool::new(false), &mut |_| {}).unwrap_err();
            assert!(e.contains("pública") && e.contains("Playlist privada"), "{e}");
            let _ = std::fs::remove_dir_all(&data);
        }
    }
}
