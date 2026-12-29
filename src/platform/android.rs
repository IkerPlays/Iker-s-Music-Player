use super::Event;
use crate::library::{self, Track};
use crate::player::android::AndroidPlayer;
use crate::player::{Player, State};
use crate::settings::{Session, Settings};
use jni::objects::{JObject, JString, JValue};
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::FromRawFd;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Java {
    vm: jni::JavaVM,
    activity: jni::objects::GlobalRef,
    data: PathBuf,
}

static JAVA: OnceLock<Java> = OnceLock::new();

/// Llama a `MainActivity.bridge(orden, argumento)`.
pub fn call(command: &str, arg: &str) -> String {
    let Some(java) = JAVA.get() else { return String::new() };
    let Ok(mut env) = java.vm.attach_current_thread() else { return String::new() };
    let result: jni::errors::Result<String> = env.with_local_frame(8, |env| {
        let command = env.new_string(command)?;
        let arg = env.new_string(arg)?;
        let out: JObject = env
            .call_method(
                &java.activity,
                "bridge",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&command), JValue::Object(&arg)],
            )?
            .l()?;
        if out.is_null() {
            return Ok(String::new());
        }
        let out = JString::from(out);
        let text: String = env.get_string(&out)?.into();
        Ok(text)
    });
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result.unwrap_or_default()
}

pub fn start(android: slint::android::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info));
    let data = android.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    // SAFETY: los punteros los entrega el propio sistema y viven tanto como la actividad.
    let vm = unsafe { jni::JavaVM::from_raw(android.vm_as_ptr().cast()) };
    let Ok(vm) = vm else { return };
    let activity = {
        let Ok(mut env) = vm.attach_current_thread() else { return };
        let raw = unsafe { JObject::from_raw(android.activity_as_ptr().cast()) };
        let Ok(global) = env.new_global_ref(&raw) else { return };
        global
    };
    let _ = JAVA.set(Java { vm, activity, data: data.clone() });

    if let Err(e) = slint::android::init(android) {
        log::error!("no se pudo iniciar la interfaz: {e}");
        return;
    }
    if let Err(e) = run(data) {
        log::error!("la app se ha cerrado: {e}");
    }
}

fn run(data: PathBuf) -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;
    let session: Session = crate::settings::load(&data.join("sesion.json"));
    let window = crate::AppWindow::new()?;
    let controller = crate::app::Controller::new(&window, Platform::new(&session), data);
    controller.start();
    window.run()?;
    controller.shutdown();
    Ok(())
}

pub struct Platform {
    pub player: AndroidPlayer,
}

impl Platform {
    fn new(session: &Session) -> Self {
        Platform { player: AndroidPlayer::new(session.queue.clone()) }
    }

    pub fn data_dir() -> PathBuf {
        JAVA.get().map(|j| j.data.clone()).unwrap_or_default()
    }

    /// Carpetas concedidas por el sistema.
    pub fn default_folders() -> Vec<String> {
        serde_json::from_str(&call("folders", "")).unwrap_or_default()
    }

    pub fn scan_job(&self, _settings: &Settings, known: HashMap<String, Track>) -> Box<dyn FnOnce() -> Vec<Track> + Send> {
        Box::new(move || {
            let mut tracks: Vec<Track> = serde_json::from_str(&call("scan", "")).unwrap_or_default();
            for t in &mut tracks {
                // Los archivos de carpetas propias llegan sin etiquetas.
                if t.duration > 0.0 {
                    continue;
                }
                match known.get(&t.id).filter(|k| k.modified == t.modified) {
                    Some(k) => *t = Track { source: t.source.clone(), ..k.clone() },
                    None => {
                        if let Some(f) = Platform::open(&t.id) {
                            library::read_tags(f, t);
                        }
                    }
                }
            }
            library::sort(&mut tracks);
            tracks
        })
    }

    pub fn volumes_signature(&self) -> String {
        call("volumes", "")
    }

    pub fn open(id: &str) -> Option<File> {
        let fd: i32 = call("open", id).parse().ok()?;
        // SAFETY: Java entrega el descriptor con `detachFd`; ahora es nuestro.
        (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
    }

    /// En Android las canciones no están en una carpeta donde se pueda escribir al lado.
    pub const CAN_SAVE_SIDECAR: bool = false;
    pub fn save_sidecar(_id: &str, _text: &str) -> Result<(), String> {
        Err("No disponible en Android".into())
    }

    pub fn sidecar(id: &str) -> Option<String> {
        use std::io::Read;
        let uri = call("sidecar", id);
        if uri.is_empty() {
            return None;
        }
        let mut bytes = Vec::new();
        Platform::open(&uri)?.take(1_000_000).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn pick_folder(&self) {
        call("pickFolder", "");
    }

    pub fn forget_folder(&self, folder: &str) {
        call("forget", folder);
    }

    pub fn update_tracks(&mut self, tracks: &[Track]) {
        self.player.update_tracks(tracks);
    }

    pub fn restore(&mut self, position: f64) {
        self.player.restore(position);
    }

    pub fn set_sleep(&mut self, minutes: i32) -> bool {
        // Lo cuenta el servicio: la app puede estar cerrada cuando venza.
        call("sleep", &minutes.to_string());
        true
    }

    pub fn save_into(&self, session: &mut Session) {
        session.queue = self.player.saved_queue();
    }

    pub fn init_media(&mut self, _window: &slint::Window) {}

    pub fn publish(&mut self, _track: Option<&Track>, _state: &State) {}

    pub fn events(&mut self) -> Vec<Event> {
        let list: Vec<String> = serde_json::from_str(&call("events", "")).unwrap_or_default();
        list.into_iter()
            .filter_map(|e| match e.as_str() {
                "back" => Some(Event::Back),
                "rescan" => Some(Event::Rescan),
                _ => e.strip_prefix("folder:").map(|f| Event::Folder(f.to_string())),
            })
            .collect()
    }

    pub fn tick(&mut self) {}

    pub fn player(&mut self) -> &mut dyn Player {
        &mut self.player
    }

    pub fn install(&mut self, file: &Path, _reopen: bool) -> Result<bool, String> {
        match call("install", &file.to_string_lossy()) {
            e if e.is_empty() => Ok(false),
            e => Err(e),
        }
    }
}

/// En Android el sistema ya gestiona la memoria de la app en segundo plano.
pub fn trim_memory() {}
