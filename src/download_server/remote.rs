//! Cliente ligero del servidor de descargas: lo usa Android (y cualquier PC que use el servidor de otra
//! persona). No arranca nada local: solo habla con la API de Netlify con tu API key, baja las canciones de
//! una en una y las deja en disco. Si no hay trabajos, el hilo duerme sin hacer ninguna petición.

use super::api_client::{ApiError, Netlify};
use super::controller::{fetch_job_files, Event};
use super::models::{JobView, COMPLETED};
use crate::importer::{self, Source};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// Una descarga no puede llevar más de esto en marcha (el servidor tiene sus propios límites).
const JOB_LIMIT: Duration = Duration::from_secs(45 * 60);
const POLL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct RemoteConfig {
    pub netlify_url: String,
    pub api_key: String,
    /// Carpeta donde caen las canciones (en Android, una carpeta temporal que luego se pasa a la música).
    pub out_root: PathBuf,
}

enum Cmd {
    Search(String),
    Submit(String),
    Cancel(String),
    Check,
    Stop,
}

pub struct Remote {
    tx: Sender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
}

impl Remote {
    pub fn start(cfg: RemoteConfig, emit: Emit) -> Result<Remote, String> {
        if cfg.api_key.trim().len() < 24 {
            return Err("Falta la API key (mínimo 24 caracteres) en Ajustes.".into());
        }
        let netlify = Netlify::new(&cfg.netlify_url, &cfg.api_key)?;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("download-client".into())
            .spawn(move || run(netlify, cfg.out_root, rx, emit, flag))
            .map_err(|e| e.to_string())?;
        Ok(Remote { tx, thread: Some(thread), cancel })
    }

    pub fn search(&self, query: &str) {
        let _ = self.tx.send(Cmd::Search(query.to_string()));
    }

    /// Enlace de Spotify o YouTube Music (canción, álbum o playlist). Se hace cola y se baja de una en una.
    pub fn submit(&self, url: &str) {
        let _ = self.tx.send(Cmd::Submit(url.to_string()));
    }

    pub fn cancel(&self, id: &str) {
        let _ = self.tx.send(Cmd::Cancel(id.to_string()));
    }

    pub fn check(&self) {
        let _ = self.tx.send(Cmd::Check);
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Worker {
    netlify: Netlify,
    out: PathBuf,
    emit: Emit,
    cancel: Arc<AtomicBool>,
    queue: VecDeque<(&'static str, String)>,
    jobs: Vec<JobView>,
    current: Option<(String, Instant)>,
    errors: u8,
    /// Hay una bajada de archivos en curso en otro hilo (así la búsqueda, cancelar o salir no esperan).
    fetching: Arc<AtomicBool>,
}

fn run(netlify: Netlify, out: PathBuf, rx: std::sync::mpsc::Receiver<Cmd>, emit: Emit, cancel: Arc<AtomicBool>) {
    let mut w = Worker { netlify, out, emit, cancel, queue: VecDeque::new(), jobs: Vec::new(), current: None, errors: 0, fetching: Arc::new(AtomicBool::new(false)) };
    loop {
        let busy = w.current.is_some() || !w.queue.is_empty();
        let cmd = if busy {
            match rx.recv_timeout(POLL) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            // Sin trabajo no se pregunta nada a nadie: se espera una orden.
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        match cmd {
            Some(Cmd::Stop) => return,
            Some(Cmd::Search(q)) => match w.netlify.search(&q) {
                Ok(hits) => (w.emit)(Event::Results(hits)),
                Err(e) => (w.emit)(Event::Note(e.to_string())),
            },
            Some(Cmd::Check) => match w.netlify.online() {
                Ok(true) => (w.emit)(Event::Note("Servidor de descargas encendido.".into())),
                Ok(false) => (w.emit)(Event::Note("El servidor de descargas está apagado.".into())),
                Err(e) => (w.emit)(Event::Note(e.to_string())),
            },
            Some(Cmd::Submit(url)) => match importer::detect(&url) {
                Ok((source, clean)) => {
                    let engine = if source == Source::Spotify { "spotify" } else { "youtube-music" };
                    if w.queue.len() >= 40 {
                        (w.emit)(Event::Note("La cola está llena; espera a que termine alguna.".into()));
                    } else {
                        w.queue.push_back((engine, clean));
                        let n = w.queue.len() + usize::from(w.current.is_some());
                        if n > 1 {
                            (w.emit)(Event::Note(format!("En cola: {n} descargas, se bajan de una en una.")));
                        }
                    }
                }
                Err(e) => (w.emit)(Event::Note(e)),
            },
            Some(Cmd::Cancel(id)) => {
                if let Err(e) = w.netlify.cancel(&id) {
                    (w.emit)(Event::Note(e.to_string()));
                }
            }
            None => {}
        }
        w.tick();
    }
}

impl Worker {
    fn publish(&self) {
        (self.emit)(Event::Jobs(self.jobs.clone()));
    }

    fn give_up(&mut self, why: String) {
        self.current = None;
        self.queue.clear();
        (self.emit)(Event::Note(why));
    }

    fn tick(&mut self) {
        if self.current.is_none() {
            let Some((engine, url)) = self.queue.pop_front() else { return };
            match self.netlify.create_job(engine, &url) {
                Ok(job) => {
                    self.current = Some((job.id.clone(), Instant::now()));
                    self.errors = 0;
                    self.jobs.insert(0, job);
                    self.jobs.truncate(30);
                    self.publish();
                }
                Err(ApiError::Offline) => return self.give_up("El servidor de descargas está apagado. Pídele a quien lo lleva que lo encienda.".into()),
                Err(e @ ApiError::Http(401, _)) => return self.give_up(e.to_string()),
                Err(e) => (self.emit)(Event::Note(e.to_string())),
            }
            return;
        }
        let Some((id, since)) = self.current.clone() else { return };
        if since.elapsed() > JOB_LIMIT {
            return self.give_up("La descarga tardó demasiado y se dejó de seguir.".into());
        }
        let fresh = match self.netlify.job(&id) {
            Ok(j) => {
                self.errors = 0;
                j
            }
            Err(ApiError::Offline) => return self.give_up("El servidor de descargas se apagó.".into()),
            Err(e) => {
                self.errors += 1;
                if self.errors >= 8 {
                    return self.give_up(format!("Se perdió el contacto con el servidor: {e}"));
                }
                return;
            }
        };
        let changed = self.jobs.iter().find(|j| j.id == id).is_none_or(|j| *j != fresh);
        if let Some(slot) = self.jobs.iter_mut().find(|j| j.id == id) {
            *slot = fresh.clone();
        }
        if changed {
            self.publish();
        }
        if !fresh.finished() {
            return;
        }
        if fresh.status == COMPLETED && self.fetching.load(Ordering::Acquire) {
            return; // aún se están bajando los archivos del anterior: se vuelve a mirar en el próximo ciclo
        }
        self.current = None;
        if fresh.status == COMPLETED {
            // La ruta del servidor es de otro ordenador: aquí se baja todo por la API.
            let mut job = fresh.clone();
            job.path.clear();
            let (netlify, out, emit, cancel, flag) = (self.netlify.clone(), self.out.clone(), self.emit.clone(), self.cancel.clone(), self.fetching.clone());
            flag.store(true, Ordering::Release);
            let spawned = std::thread::Builder::new().name("download-files".into()).spawn({
                let flag = flag.clone();
                move || {
                    let result = fetch_job_files(&netlify, &job, &out, &cancel);
                    flag.store(false, Ordering::Release);
                    emit(Event::Imported { job: fresh, result });
                }
            });
            if spawned.is_err() {
                flag.store(false, Ordering::Release);
                (self.emit)(Event::Note("No se pudo empezar a bajar los archivos.".into()));
            }
        } else {
            let why = fresh.error.clone().unwrap_or_else(|| "La descarga no se pudo completar.".into());
            (self.emit)(Event::Note(format!("«{}»: {why}", if fresh.name.is_empty() { &fresh.url } else { &fresh.name })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::api_client::mock::serve;
    use super::*;
    use std::sync::Mutex;

    const KEY: &str = "k-aaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const TRACK: &str = "https://open.spotify.com/track/2Fxmhks0bxGSBdJ92vM42m";

    fn json(v: &str) -> (u16, String, Vec<u8>) {
        (200, "application/json".into(), v.as_bytes().to_vec())
    }

    fn wait(events: &Names, what: &str) {
        for _ in 0..200 {
            if events.lock().unwrap().iter().any(|e| e.starts_with(what)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no llegó «{what}»: {:?}", events.lock().unwrap());
    }

    type Names = Arc<Mutex<Vec<String>>>;
    type Events = Arc<Mutex<Vec<Event>>>;

    fn collector() -> (Emit, Names, Events) {
        let names = Arc::new(Mutex::new(Vec::new()));
        let all = Arc::new(Mutex::new(Vec::new()));
        let (n2, a2) = (names.clone(), all.clone());
        let emit: Emit = Arc::new(move |e| {
            let name = match &e {
                Event::Results(r) => format!("results:{}", r.len()),
                Event::Imported { result, .. } => format!("imported:{}", result.as_ref().map(|i| i.files.len()).unwrap_or(0)),
                Event::Note(n) => format!("note:{n}"),
                Event::Jobs(j) => format!("jobs:{}", j.len()),
                _ => "other".into(),
            };
            n2.lock().unwrap().push(name);
            a2.lock().unwrap().push(e);
        });
        (emit, names, all)
    }

    #[test]
    fn refuses_to_start_without_a_real_key_or_https() {
        let (emit, _, _) = collector();
        let cfg = |url: &str, key: &str| RemoteConfig { netlify_url: url.into(), api_key: key.into(), out_root: PathBuf::from("/tmp/x") };
        assert!(Remote::start(cfg("https://a.netlify.app", "corta"), emit.clone()).is_err());
        assert!(Remote::start(cfg("http://evil.com", KEY), emit).is_err());
    }

    #[test]
    fn search_then_download_one_track_end_to_end() {
        let (url, _) = serve(|req| {
            if req.starts_with("GET /api/search/spotify?q=bad") {
                json(&format!(r#"{{"results":[{{"id":"a","title":"bad guy","artist":"Billie Eilish","duration_ms":194000,"url":"{TRACK}"}}]}}"#))
            } else if req == "POST /api/download/spotify" {
                (202, "application/json".into(), br#"{"id":"0123456789abcdef","status":"QUEUED"}"#.to_vec())
            } else if req == "GET /api/jobs/0123456789abcdef" {
                json(r#"{"id":"0123456789abcdef","status":"COMPLETED","progress":100,"name":"bad guy","processed":1,"total":1,"path":"/ruta/del/otro/pc","files":[{"index":0,"name":"Billie Eilish - bad guy.mp3","rel":"Billie Eilish - bad guy.mp3","size":3}]}"#)
            } else if req == "GET /api/jobs/0123456789abcdef/file?index=0" {
                (200, "audio/mpeg".into(), b"mp3".to_vec())
            } else {
                (404, "application/json".into(), br#"{"error":"no"}"#.to_vec())
            }
        });
        let out = std::env::temp_dir().join(format!("ds-remote-{}", std::process::id()));
        let (emit, names, all) = collector();
        let r = Remote::start(RemoteConfig { netlify_url: url, api_key: KEY.into(), out_root: out.clone() }, emit).unwrap();
        r.search("bad guy");
        wait(&names, "results:1");
        r.submit(TRACK);
        wait(&names, "imported:1");
        let events = all.lock().unwrap();
        let imported = events.iter().find_map(|e| if let Event::Imported { result: Ok(i), .. } = e { Some(i) } else { None }).unwrap();
        assert!(imported.files[0].starts_with(&out), "baja a la carpeta de salida, no a la ruta del otro PC: {:?}", imported.files);
        assert_eq!(std::fs::read(&imported.files[0]).unwrap(), b"mp3");
        drop(events);
        drop(r);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn offline_server_clears_the_queue_with_a_clear_message() {
        let (url, seen) = serve(|_| (503, "application/json".into(), br#"{"status":"offline","error":"Download server is currently offline"}"#.to_vec()));
        let (emit, names, _) = collector();
        let r = Remote::start(RemoteConfig { netlify_url: url, api_key: KEY.into(), out_root: std::env::temp_dir().join("ds-off") }, emit).unwrap();
        r.submit(TRACK);
        r.submit("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC");
        wait(&names, "note:El servidor de descargas está apagado");
        std::thread::sleep(Duration::from_millis(500));
        let after_both = seen.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(seen.lock().unwrap().len(), after_both, "una vez apagado no reintenta ni sondea solo");
        assert!(after_both <= 2, "cada pedido se intenta una sola vez");
        r.submit("https://example.com/nada");
        wait(&names, "note:");
        drop(r);
    }
}
