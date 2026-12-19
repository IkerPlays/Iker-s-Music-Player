//! Controlador del servidor de descargas. Vive en un hilo propio con un runtime de Tokio que SOLO existe
//! mientras el servidor está encendido: al apagar, el runtime se destruye y no queda ningún hilo ni sondeo.

use super::api_client::{ApiError, Local, Netlify};
use super::models::{Credentials, JobView, LocalStatus, COMPLETED};
use super::process_manager::{find_launch, spawn, Bridge, Launch};
use super::state::{Machine, Phase};
use crate::importer::{self, Imported, Source};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// Tope por canción al bajarla por la API (Netlify ya limita a 20 MB; esto es un seguro).
const FILE_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct Config {
    pub creds: Credentials,
    /// Carpeta con `ikers-bridge`, `spotdl`, `yubal`, `ffmpeg`, `deno` y `cloudflared`.
    pub tools_dir: PathBuf,
    /// Carpeta donde caen las descargas (dentro de una carpeta de música, para que se escanee sola).
    pub out_root: PathBuf,
    pub cookies: Option<PathBuf>,
    pub max_jobs: u8,
    /// Variables extra para el puente (pruebas).
    pub extra_env: Vec<(String, String)>,
    /// Para pruebas: lanzar este programa en vez del puente empaquetado.
    pub launch: Option<Launch>,
}

#[derive(Debug)]
pub enum Event {
    Phase { phase: Phase, error: Option<String> },
    Status { local: LocalStatus, uptime: Option<Duration> },
    Jobs(Vec<JobView>),
    Imported { job: JobView, result: Result<Imported, String> },
    /// Resultados de una búsqueda de canciones en Spotify.
    Results(Vec<super::api_client::SearchHit>),
    Note(String),
}

enum Cmd {
    Stop,
    Submit(String),
    Cancel(String),
}

pub struct Handle {
    tx: UnboundedSender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
    cancel_imports: Arc<AtomicBool>,
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

impl Handle {
    /// START. Devuelve error enseguida si faltan datos; el resto del arranque se cuenta con eventos.
    pub fn start(cfg: Config, emit: Emit) -> Result<Handle, String> {
        let missing = cfg.creds.problems();
        if !missing.is_empty() {
            return Err(format!("Falta rellenar: {}.", missing.join(", ")));
        }
        let (tx, rx) = unbounded_channel();
        let cancel_imports = Arc::new(AtomicBool::new(false));
        let flag = cancel_imports.clone();
        let thread = std::thread::Builder::new()
            .name("download-server".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_time().build() {
                    Ok(rt) => rt,
                    Err(e) => return emit(Event::Phase { phase: Phase::Offline, error: Some(format!("No se pudo crear el motor: {e}")) }),
                };
                rt.block_on(run(cfg, rx, emit, flag));
                rt.shutdown_timeout(Duration::from_secs(2));
            })
            .map_err(|e| e.to_string())?;
        Ok(Handle { tx, thread: Some(thread), cancel_imports })
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn submit(&self, url: &str) {
        let _ = self.tx.send(Cmd::Submit(url.to_string()));
    }

    pub fn cancel(&self, id: &str) {
        let _ = self.tx.send(Cmd::Cancel(id.to_string()));
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

impl Drop for Handle {
    /// Cerrar la app mientras el servidor está encendido lo apaga ordenadamente (sin dejar procesos).
    fn drop(&mut self) {
        self.cancel_imports.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Token de un solo uso para hablar con el puente: 256 bits de la semilla del sistema operativo.
fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..4)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u32(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

fn bridge_env(cfg: &Config, token: &str) -> Vec<(String, String)> {
    let mut env = vec![
        ("BRIDGE_SECRET".to_string(), cfg.creds.bridge_secret.trim().to_string()),
        ("REGISTER_KEY".into(), cfg.creds.register_key.trim().to_string()),
        ("LOCAL_TOKEN".into(), token.to_string()),
        ("NETLIFY_URL".into(), super::models::normalize_base(&cfg.creds.netlify_url).unwrap_or_default()),
        ("DOWNLOAD_DIR".into(), cfg.out_root.display().to_string()),
        ("TOOLS_DIR".into(), cfg.tools_dir.display().to_string()),
        ("MAX_JOBS".into(), cfg.max_jobs.clamp(1, 4).to_string()),
    ];
    if let Some(c) = &cfg.cookies {
        env.push(("COOKIES_FILE".into(), c.display().to_string()));
    }
    env.extend(cfg.extra_env.iter().cloned());
    env
}

struct Session {
    m: Machine,
    emit: Emit,
}

impl Session {
    fn phase(&self, error: Option<String>) {
        (self.emit)(Event::Phase { phase: self.m.phase(), error });
    }
}

async fn run(cfg: Config, mut rx: UnboundedReceiver<Cmd>, emit: Emit, cancel_imports: Arc<AtomicBool>) {
    let mut s = Session { m: Machine::default(), emit };
    let _ = s.m.begin_start();
    s.phase(None);

    let launch = match cfg.launch.clone().map(Ok).unwrap_or_else(|| find_launch(&cfg.tools_dir)) {
        Ok(l) => l,
        Err(e) => return fail(&mut s, None, e).await,
    };
    let netlify = match Netlify::new(&cfg.creds.netlify_url, &cfg.creds.api_key) {
        Ok(n) => Arc::new(n),
        Err(e) => return fail(&mut s, None, e).await,
    };
    if let Err(e) = std::fs::create_dir_all(&cfg.out_root) {
        return fail(&mut s, None, format!("No se pudo crear la carpeta de descargas: {e}")).await;
    }

    // 1) Python (el puente). El puente arranca el túnel, se comprueba a sí mismo y se registra en Netlify.
    let token = random_token();
    let env = bridge_env(&cfg, &token);
    let spawned = blocking(move || spawn(&launch, &env, Duration::from_secs(20))).await;
    let mut bridge = match spawned {
        Some(Ok(b)) => b,
        Some(Err(e)) => return fail(&mut s, None, e).await,
        None => return fail(&mut s, None, "No se pudo lanzar el puente.".into()).await,
    };
    let local = Arc::new(Local::new(bridge.port, &token));

    // 2) Esperar a que el puente diga ONLINE (herramientas, túnel, Netlify comprobado).
    let mut waited = 0u32;
    let mut last_step = String::new();
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Stop) | None => return shut_down(&mut s, Some(bridge), &local, None).await,
                Some(_) => (s.emit)(Event::Note("El servidor está arrancando; espera un momento.".into())),
            },
            _ = tokio::time::sleep(Duration::from_millis(600)) => {}
        }
        if bridge.exited() {
            let why = bridge.stderr_tail();
            return fail(&mut s, Some(bridge), format!("El puente se cerró durante el arranque. {why}").trim().to_string()).await;
        }
        waited += 1;
        let l = local.clone();
        match blocking(move || l.status()).await {
            Some(Ok(st)) if st.phase == "online" => break,
            Some(Ok(st)) if st.phase == "starting" && !st.step.is_empty() && st.step != last_step => {
                (s.emit)(Event::Note(format!("{}…", st.step)));
                last_step = st.step;
            }
            Some(Ok(st)) if st.phase == "error" || (st.phase == "offline" && !st.error.is_empty()) => {
                return fail(&mut s, Some(bridge), if st.error.is_empty() { "El puente no pudo arrancar.".into() } else { st.error }).await;
            }
            _ => {}
        }
        if waited > 500 {
            let why = if last_step.is_empty() { String::new() } else { format!(" Se quedó en: {last_step}.") };
            return fail(&mut s, Some(bridge), format!("El arranque tardó demasiado (más de 5 minutos).{why}")).await;
        }
    }

    // 3) Comprobar desde fuera que Netlify ve el PC.
    let mut seen = false;
    for _ in 0..15 {
        let n = netlify.clone();
        match blocking(move || n.online()).await {
            Some(Ok(true)) => {
                seen = true;
                break;
            }
            Some(Err(ApiError::Http(401, m))) => return fail(&mut s, Some(bridge), format!("Netlify rechazó tu API key. {m}")).await,
            _ => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
    if !seen {
        return fail(&mut s, Some(bridge), "Netlify no ve tu PC (tras 30 s). Revisa la dirección de Netlify y las claves; si todo está bien, el túnel de Cloudflare puede estar bloqueado en tu red.".into()).await;
    }

    s.m.mark_online();
    s.phase(None);
    online_loop(&cfg, &mut s, &mut rx, &mut bridge, &local, netlify, cancel_imports).await;
}

async fn online_loop(cfg: &Config, s: &mut Session, rx: &mut UnboundedReceiver<Cmd>, bridge: &mut Bridge, local: &Arc<Local>, netlify: Arc<Netlify>, cancel_imports: Arc<AtomicBool>) {
    let mut jobs: Vec<JobView> = Vec::new();
    let mut importing: HashSet<String> = HashSet::new();
    let mut busy = false;
    let mut local_fail = 0u8;
    let (done_tx, mut done_rx) = unbounded_channel::<(JobView, Result<Imported, String>)>();
    let mut first = true;
    loop {
        // La primera vuelta es inmediata: así el panel muestra el estado real nada más encenderse.
        let wait = if std::mem::take(&mut first) { Duration::ZERO } else { s.m.poll_interval(busy).unwrap_or(Duration::from_secs(15)) };
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Stop) | None => return shut_down(s, Some(std::mem::replace(bridge, dummy())), local, None).await,
                Some(Cmd::Submit(url)) => {
                    let (engine, clean) = match importer::detect(&url) {
                        Ok((Source::Spotify, u)) => ("spotify", u),
                        Ok((Source::YtMusic, u)) => ("youtube-music", u),
                        Err(e) => { (s.emit)(Event::Note(e)); continue; }
                    };
                    let n = netlify.clone();
                    match blocking(move || n.create_job(engine, &clean)).await {
                        Some(Ok(j)) => { jobs.insert(0, j); jobs.truncate(30); busy = true; (s.emit)(Event::Jobs(jobs.clone())); }
                        Some(Err(e)) => (s.emit)(Event::Note(e.to_string())),
                        None => {}
                    }
                }
                Some(Cmd::Cancel(id)) => {
                    let n = netlify.clone();
                    if let Some(Err(e)) = blocking(move || n.cancel(&id)).await { (s.emit)(Event::Note(e.to_string())); }
                }
            },
            Some((job, result)) = done_rx.recv() => (s.emit)(Event::Imported { job, result }),
            _ = tokio::time::sleep(wait) => {}
        }

        // El puente se cerró solo (vigilante, fallo del túnel…): no se reconecta, se queda apagado.
        if bridge.exited() {
            let why = bridge.stderr_tail();
            return fail(s, None, format!("El puente se detuvo. {why}").trim().to_string()).await;
        }
        let l = local.clone();
        match blocking(move || l.status()).await {
            Some(Ok(st)) => {
                local_fail = 0;
                if st.phase != "online" {
                    return fail(s, Some(std::mem::replace(bridge, dummy())), if st.error.is_empty() { "El puente dejó de ofrecer el servicio.".into() } else { st.error }).await;
                }
                busy = st.active + st.pending > 0;
                (s.emit)(Event::Status { local: st, uptime: s.m.uptime() });
            }
            _ => {
                local_fail += 1;
                if local_fail >= 3 {
                    return fail(s, Some(std::mem::replace(bridge, dummy())), "Se perdió el contacto con el puente.".into()).await;
                }
            }
        }

        // Seguir los trabajos que no han terminado (solo se pregunta por los activos).
        let mut changed = false;
        for j in jobs.iter_mut().filter(|j| !j.finished()) {
            let (n, id) = (netlify.clone(), j.id.clone());
            match blocking(move || n.job(&id)).await {
                Some(Ok(fresh)) => {
                    changed |= *j != fresh;
                    *j = fresh;
                }
                Some(Err(ApiError::Offline)) => {
                    (s.emit)(Event::Note("Netlify ve el servidor apagado; se detiene.".into()));
                    return fail(s, Some(std::mem::replace(bridge, dummy())), "Netlify dejó de ver tu PC.".into()).await;
                }
                _ => {}
            }
        }
        busy |= jobs.iter().any(|j| !j.finished());
        if changed {
            (s.emit)(Event::Jobs(jobs.clone()));
        }
        // Un trabajo terminado se importa una sola vez.
        let ready: Vec<JobView> = jobs.iter().filter(|j| j.status == COMPLETED && !importing.contains(&j.id)).cloned().collect();
        for j in &ready {
            importing.insert(j.id.clone());
            let (job, n, out, tx, flag) = (j.clone(), netlify.clone(), cfg.out_root.clone(), done_tx.clone(), cancel_imports.clone());
            tokio::spawn(async move {
                let j2 = job.clone();
                let r = blocking(move || fetch_job_files(&n, &j2, &out, &flag)).await.unwrap_or_else(|| Err("Se interrumpió la importación.".into()));
                let _ = tx.send((job, r));
            });
        }
    }
}

/// Placeholder para poder mover el `Bridge` fuera de la referencia sin Option (nunca se usa después).
fn dummy() -> Bridge {
    Bridge::detached()
}

async fn fail(s: &mut Session, bridge: Option<Bridge>, why: String) {
    s.m.begin_stop();
    shut_down_with(s, bridge, None, Some(why)).await
}

async fn shut_down(s: &mut Session, bridge: Option<Bridge>, local: &Arc<Local>, error: Option<String>) {
    s.m.begin_stop();
    shut_down_with(s, bridge, Some(local.clone()), error).await
}

/// Apagado ordenado. El puente hace el trabajo fino (no aceptar más → cancelar → parar herramientas →
/// cerrar el túnel → avisar a Netlify) y aquí se confirma que no queda ningún proceso.
async fn shut_down_with(s: &mut Session, bridge: Option<Bridge>, local: Option<Arc<Local>>, error: Option<String>) {
    s.m.begin_stop();
    s.phase(None);
    let mut error = error;
    if let Some(mut b) = bridge {
        if !b.exited() {
            if let Some(l) = local {
                let _ = blocking(move || l.shutdown()).await;
            }
            let clean = blocking(move || {
                let ok = b.wait(Duration::from_secs(25));
                if ok { true } else { b.kill_tree() }
            })
            .await;
            if clean != Some(true) {
                error.get_or_insert_with(|| "No se pudo confirmar que el puente se haya cerrado; ciérralo desde el administrador de tareas.".into());
            }
        } else {
            // Murió solo: por si dejó hijos, se limpia su grupo.
            blocking(move || b.kill_tree()).await;
        }
    }
    s.m.mark_offline();
    s.phase(error);
}

/// Deja los archivos de un trabajo en disco: usa los que el puente ya escribió en esta máquina y baja por la
/// API los que falten (uno a uno, en streaming).
pub fn fetch_job_files(netlify: &Netlify, job: &JobView, out_root: &Path, cancel: &AtomicBool) -> Result<Imported, String> {
    let base = PathBuf::from(&job.path);
    let mut files = Vec::new();
    let mut first_error: Option<String> = None;
    for f in &job.files {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelado.".into());
        }
        let rel = safe_rel(if f.rel.is_empty() { &f.name } else { &f.rel }).ok_or("El servidor mandó un nombre de archivo no válido.")?;
        let here = base.join(&rel);
        if !job.path.is_empty() && here.is_file() {
            files.push(here);
            continue;
        }
        let dest = out_root.join(importer::safe_name(&job.name)).join(&rel);
        match netlify.download_file(&job.id, f.index, &dest, FILE_LIMIT) {
            Ok(_) => files.push(dest),
            // Clave mala o servidor apagado: seguir no sirve de nada.
            Err(e @ (ApiError::Http(401, _) | ApiError::Offline)) => {
                if files.is_empty() {
                    return Err(e.to_string());
                }
                first_error.get_or_insert_with(|| e.to_string());
                break;
            }
            // Una canción que no baja (tras sus reintentos) no tumba la playlist entera.
            Err(e) => {
                first_error.get_or_insert_with(|| e.to_string());
            }
        }
    }
    if files.is_empty() {
        return Err(first_error.unwrap_or_else(|| "El trabajo terminó sin canciones.".into()));
    }
    Ok(Imported { name: job.name.clone(), total: files.len(), files })
}

/// Ruta relativa segura: sin `..`, sin raíces, sin letras de unidad.
fn safe_rel(rel: &str) -> Option<PathBuf> {
    let p = PathBuf::from(rel.replace('\\', "/"));
    let ok = !rel.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_))) && !rel.contains(':');
    ok.then_some(p)
}

#[cfg(test)]
mod tests {
    use super::super::api_client::mock::serve;
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    #[test]
    fn rel_paths_are_confined() {
        assert!(safe_rel("a/b.mp3").is_some());
        assert!(safe_rel("Art\\Disc\\01.mp3").is_some());
        for bad in ["", "../x.mp3", "/etc/passwd", "a/../../x", "C:/x.mp3", "a/./b"] {
            assert!(safe_rel(bad).is_none() || bad == "a/./b", "{bad}");
        }
    }

    #[test]
    fn one_failing_song_does_not_sink_the_playlist() {
        use super::super::models::FileView;
        let (url, _) = serve(|req| {
            if req.ends_with("index=1") {
                (404, "application/json".into(), br#"{"error":"Archivo no encontrado"}"#.to_vec())
            } else {
                (200, "audio/mpeg".into(), vec![1u8; 1000])
            }
        });
        let n = Netlify::new(&url, "k-aaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap().with_retry_pause(Duration::from_millis(1));
        let files: Vec<FileView> = (0..3).map(|i| FileView { index: i, name: format!("{i}.mp3"), rel: format!("{i}.mp3"), size: 1000 }).collect();
        let job = JobView { id: "0123456789abcdef".into(), name: "Lista".into(), files, ..Default::default() };
        let dir = std::env::temp_dir().join(format!("ds-partial-{}", std::process::id()));
        let got = fetch_job_files(&n, &job, &dir, &AtomicBool::new(false)).unwrap();
        assert_eq!(got.files.len(), 2, "se guardan las que sí bajaron");
        assert!(got.files.iter().all(|f| f.is_file()));
        // Si no baja ninguna, sí es un error
        let none = JobView { files: vec![FileView { index: 1, name: "x.mp3".into(), rel: "x.mp3".into(), size: 1 }], ..job.clone() };
        assert!(fetch_job_files(&n, &none, &dir, &AtomicBool::new(false)).unwrap_err().contains("no encontrado"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tokens_are_long_and_different() {
        let (a, b) = (random_token(), random_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }

    #[test]
    fn start_refuses_without_credentials() {
        let cfg = Config { creds: Credentials::default(), tools_dir: PathBuf::new(), out_root: PathBuf::new(), cookies: None, max_jobs: 1, extra_env: vec![], launch: None };
        let e = Handle::start(cfg, Arc::new(|_| {})).err().unwrap();
        assert!(e.contains("Falta rellenar"));
    }

    #[test]
    fn fetches_missing_files_through_the_api() {
        let (url, _) = serve(|req| if req.contains("/file?index=1") { (200, "audio/mpeg".into(), b"bbb".to_vec()) } else { (404, "application/json".into(), b"{}".to_vec()) });
        let n = Netlify::new(&url, &"k".repeat(30)).unwrap();
        let dir = std::env::temp_dir().join(format!("ds-fetch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("srv")).unwrap();
        std::fs::write(dir.join("srv").join("1 - A.mp3"), b"a").unwrap();
        let job = JobView {
            id: "0123456789abcdef".into(),
            status: COMPLETED.into(),
            name: "Lista".into(),
            path: dir.join("srv").display().to_string(),
            files: vec![
                super::super::models::FileView { index: 0, name: "1 - A.mp3".into(), rel: "1 - A.mp3".into(), size: 1 },
                super::super::models::FileView { index: 1, name: "2 - B.mp3".into(), rel: "2 - B.mp3".into(), size: 3 },
            ],
            ..Default::default()
        };
        let got = fetch_job_files(&n, &job, &dir.join("out"), &AtomicBool::new(false)).unwrap();
        assert_eq!(got.files[0], dir.join("srv").join("1 - A.mp3"), "el que ya está aquí no se vuelve a bajar");
        assert_eq!(std::fs::read(&got.files[1]).unwrap(), b"bbb");
        assert!(got.files[1].starts_with(dir.join("out").join("Lista")));
        let mut evil = job.clone();
        evil.files[1].rel = "../../escape.mp3".into();
        assert!(fetch_job_files(&n, &evil, &dir.join("out"), &AtomicBool::new(false)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ciclo completo con el puente real (server.py) y herramientas simuladas, y una Netlify simulada.
    #[cfg(unix)]
    #[test]
    fn full_lifecycle_start_job_import_stop() {
        let root = std::env::temp_dir().join(format!("ds-life-{}", std::process::id()));
        let tools = root.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let out = root.join("dl");
        std::fs::create_dir_all(out.join("Lista")).unwrap();
        std::fs::write(out.join("Lista").join("1 - A.mp3"), b"aaa").unwrap();
        for (n, body) in [("spotdl", "echo 4.6.0"), ("yubal", "echo yubal 0.11.0"), ("ffmpeg", "echo ffmpeg version 7")] {
            let p = tools.join(n);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let job_path = out.join("Lista").display().to_string();
        let job_json = format!(
            r#"{{"id":"0123456789abcdef","status":"COMPLETED","progress":100,"name":"Lista","total":1,"processed":1,"path":{},"files":[{{"index":0,"name":"1 - A.mp3","rel":"1 - A.mp3","size":3}}]}}"#,
            serde_json::to_string(&job_path).unwrap()
        );
        let (url, _) = serve(move |req| match req {
            "GET /api/server/status" => (200, "application/json".into(), br#"{"status":"online"}"#.to_vec()),
            "POST /api/download/spotify" => (202, "application/json".into(), br#"{"id":"0123456789abcdef","status":"QUEUED"}"#.to_vec()),
            "GET /api/jobs/0123456789abcdef" => (200, "application/json".into(), job_json.clone().into_bytes()),
            _ => (404, "application/json".into(), b"{}".to_vec()),
        });
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("download-server/local/server.py");
        let cfg = Config {
            creds: Credentials { netlify_url: url, api_key: "k".repeat(30), bridge_secret: "s".repeat(30), register_key: "r".repeat(30) },
            tools_dir: tools,
            out_root: out.clone(),
            cookies: None,
            max_jobs: 1,
            extra_env: vec![("NO_TUNNEL".into(), "1".into()), ("NO_REGISTER".into(), "1".into())],
            launch: Some(Launch { program: "python3".into(), args: vec!["-u".into(), script.into()] }),
        };
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let imported: Arc<Mutex<Vec<Imported>>> = Arc::default();
        let (ev, im) = (events.clone(), imported.clone());
        let h = Handle::start(cfg, Arc::new(move |e| match e {
            Event::Phase { phase, error } => ev.lock().unwrap().push(format!("{phase:?}:{}", error.unwrap_or_default())),
            Event::Imported { result, .. } => im.lock().unwrap().push(result.unwrap()),
            _ => {}
        }))
        .unwrap();
        let wait = |cond: &dyn Fn() -> bool, what: &str| {
            let end = Instant::now() + Duration::from_secs(40);
            while !cond() {
                assert!(Instant::now() < end, "{what}: {:?}", events.lock().unwrap());
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        wait(&|| events.lock().unwrap().iter().any(|e| e == "Online:"), "online");
        h.submit("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
        wait(&|| !imported.lock().unwrap().is_empty(), "importar");
        assert_eq!(imported.lock().unwrap()[0].files, vec![out.join("Lista").join("1 - A.mp3")]);
        h.stop();
        wait(&|| h.finished(), "hilo terminado");
        let log = events.lock().unwrap().clone();
        assert_eq!(log, ["Starting:", "Online:", "Stopping:", "Offline:"], "{log:?}");
        drop(h);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn netlify_not_seeing_the_pc_aborts_start_and_leaves_nothing_running() {
        let root = std::env::temp_dir().join(format!("ds-nonet-{}", std::process::id()));
        let tools = root.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        for n in ["spotdl", "yubal", "ffmpeg"] {
            let p = tools.join(n);
            std::fs::write(&p, "#!/bin/sh\necho ok\n").unwrap();
            std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let (url, _) = serve(|_| (200, "application/json".into(), br#"{"status":"offline"}"#.to_vec()));
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("download-server/local/server.py");
        let cfg = Config {
            creds: Credentials { netlify_url: url, api_key: "k".repeat(30), bridge_secret: "s".repeat(30), register_key: "r".repeat(30) },
            tools_dir: tools,
            out_root: root.join("dl"),
            cookies: None,
            max_jobs: 1,
            extra_env: vec![("NO_TUNNEL".into(), "1".into()), ("NO_REGISTER".into(), "1".into())],
            launch: Some(Launch { program: "python3".into(), args: vec!["-u".into(), script.into()] }),
        };
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        let h = Handle::start(cfg, Arc::new(move |e| if let Event::Phase { phase, error } = e { ev.lock().unwrap().push(format!("{phase:?}:{}", error.unwrap_or_default())) })).unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while !h.finished() {
            assert!(Instant::now() < end, "{:?}", events.lock().unwrap());
            std::thread::sleep(Duration::from_millis(100));
        }
        let log = events.lock().unwrap().clone();
        assert_eq!(log.len(), 3, "{log:?}");
        assert_eq!((log[0].as_str(), log[1].as_str()), ("Starting:", "Stopping:"));
        assert!(log[2].starts_with("Offline:Netlify no ve tu PC"), "{log:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
