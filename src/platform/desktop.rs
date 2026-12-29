use super::Event;
use crate::library::{self, Track};
use crate::player::desktop::DesktopPlayer;
use crate::player::{Player, State};
use crate::settings::{Session, Settings};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const INSTANCE_PORT: u16 = 47653;

/// Devuelve al sistema la memoria que la app ya no usa. Con la ventana escondida en la
/// bandeja el Administrador de tareas pasa de decenas de MB a unos pocos.
pub fn trim_memory() {
    #[cfg(windows)]
    // SAFETY: pide al sistema que recorte el conjunto de trabajo del propio proceso.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: función de glibc sin requisitos sobre el estado del programa.
        unsafe {
            malloc_trim(0);
        }
    }
}

pub struct Platform {
    pub player: DesktopPlayer,
    media: Option<MediaControls>,
    media_tried: bool,
    events: Receiver<Event>,
    sender: Sender<Event>,
}

/// Si ya hay una copia abierta, le pide que se muestre y devuelve `None`.
pub fn single_instance() -> Option<TcpListener> {
    match TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => Some(l),
        Err(_) => {
            let mut other = TcpStream::connect(("127.0.0.1", INSTANCE_PORT)).ok();
            if let Some(s) = &mut other {
                let _ = s.write_all(b"ikers-music:show");
            }
            // Si el puerto lo usa otro programa, seguimos sin protección.
            if other.is_some() {
                None
            } else {
                TcpListener::bind(("127.0.0.1", 0)).ok()
            }
        }
    }
}

impl Platform {
    pub fn new(session: &Session, instance: TcpListener) -> Self {
        let (sender, events) = channel();
        let tx = sender.clone();
        std::thread::spawn(move || {
            for stream in instance.incoming().flatten() {
                let mut text = String::new();
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = stream.take(64).read_to_string(&mut text);
                if text == "ikers-music:show" {
                    let _ = tx.send(Event::Show);
                }
            }
        });
        Platform { player: DesktopPlayer::new(session.queue.clone()), media: None, media_tried: false, events, sender }
    }

    pub fn data_dir() -> PathBuf {
        let dir = directories::ProjectDirs::from("com", "IkerStudio", "IkersMusic")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    pub fn default_folders() -> Vec<String> {
        directories::UserDirs::new()
            .and_then(|d| d.audio_dir().map(|p| p.to_string_lossy().into_owned()))
            .into_iter()
            .collect()
    }

    /// Trabajo de escaneo, para ejecutar en un hilo aparte.
    pub fn scan_job(&self, settings: &Settings, known: HashMap<String, Track>) -> Box<dyn FnOnce() -> Vec<Track> + Send> {
        let folders = settings.folders.clone();
        Box::new(move || {
            let mut all = Vec::new();
            for f in &folders {
                all.extend(library::scan(Path::new(f), "local", &known));
            }
            for usb in usb_roots() {
                let source = format!("usb:{}", usb.to_string_lossy());
                all.extend(library::scan(&usb, &source, &known));
            }
            let mut seen = std::collections::HashSet::new();
            all.retain(|t| seen.insert(t.id.clone()));
            library::sort(&mut all);
            all
        })
    }

    /// Cambia cuando se conecta o se saca una memoria.
    pub fn volumes_signature(&self) -> String {
        usb_roots().iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("|")
    }

    pub fn open(id: &str) -> Option<File> {
        File::open(id).ok()
    }

    /// Letra en un `.lrc` junto a la canción.
    pub fn sidecar(id: &str) -> Option<String> {
        std::fs::read_to_string(Path::new(id).with_extension("lrc")).ok()
    }

    /// Guarda la letra en un `.lrc` junto a la canción, sin pisar uno que ya exista.
    pub const CAN_SAVE_SIDECAR: bool = true;
    pub fn save_sidecar(id: &str, text: &str) -> Result<(), String> {
        let path = Path::new(id).with_extension("lrc");
        if path.exists() {
            return Err("Ya hay un archivo .lrc junto a la canción".into());
        }
        std::fs::write(&path, text).map_err(|e| format!("No se pudo guardar el .lrc: {e}"))
    }

    pub fn forget_folder(&self, _folder: &str) {}

    pub fn pick_folder(&self) {
        let tx = self.sender.clone();
        std::thread::spawn(move || {
            if let Some(dir) = rfd::FileDialog::new().set_title("Carpeta con música").pick_folder() {
                let _ = tx.send(Event::Folder(dir.to_string_lossy().into_owned()));
            }
        });
    }

    pub fn update_tracks(&mut self, tracks: &[Track]) {
        self.player.update_tracks(tracks);
    }

    pub fn restore(&mut self, position: f64) {
        self.player.restore(position);
    }

    pub fn set_sleep(&mut self, minutes: i32) -> bool {
        self.player.stop_after_track(minutes < 0);
        false // En PC los minutos los cuenta la propia app.
    }

    pub fn save_into(&self, session: &mut Session) {
        session.queue = self.player.saved_queue();
    }

    /// Teclas multimedia y panel multimedia del sistema.
    /// En Windows necesita la ventana ya creada.
    pub fn init_media(&mut self, window: &slint::Window) {
        if self.media_tried {
            return;
        }
        #[cfg(windows)]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match window.window_handle().window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => return,
            }
        };
        #[cfg(not(windows))]
        let hwnd = {
            let _ = window;
            None
        };
        self.media_tried = true;
        let config = PlatformConfig { dbus_name: "ikers_music", display_name: "Iker's Music Player", hwnd };
        let Ok(mut controls) = MediaControls::new(config) else { return };
        let tx = self.sender.clone();
        let attached = controls.attach(move |e| {
            let event = match e {
                MediaControlEvent::Play => Event::Play,
                MediaControlEvent::Pause | MediaControlEvent::Stop => Event::Pause,
                MediaControlEvent::Toggle => Event::Toggle,
                MediaControlEvent::Next => Event::Next,
                MediaControlEvent::Previous => Event::Prev,
                MediaControlEvent::SetPosition(MediaPosition(p)) => Event::Seek(p.as_secs_f64()),
                MediaControlEvent::Raise => Event::Show,
                MediaControlEvent::Quit => Event::Quit,
                MediaControlEvent::Seek(SeekDirection::Forward) => Event::Next,
                MediaControlEvent::Seek(SeekDirection::Backward) => Event::Prev,
                _ => return,
            };
            let _ = tx.send(event);
        });
        if attached.is_ok() {
            self.media = Some(controls);
        }
    }

    pub fn publish(&mut self, track: Option<&Track>, state: &State) {
        let Some(media) = &mut self.media else { return };
        if let Some(t) = track {
            let _ = media.set_metadata(MediaMetadata {
                title: Some(&t.title),
                artist: Some(&t.artist),
                album: Some(&t.album),
                duration: Some(Duration::from_secs_f64(state.duration.max(0.0))),
                cover_url: None,
            });
        }
        let progress = Some(MediaPosition(Duration::from_secs_f64(state.position.max(0.0))));
        let _ = media.set_playback(if state.playing { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } });
    }

    pub fn events(&mut self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn tick(&mut self) {
        self.player.tick();
    }

    pub fn player(&mut self) -> &mut dyn Player {
        &mut self.player
    }

    pub fn install(&mut self, file: &Path, reopen: bool) -> Result<bool, String> {
        crate::updater::install(file, reopen)
    }
}

#[cfg(windows)]
fn usb_roots() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    (2..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let letter = (b'A' + i) as char;
            let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
            // 2 = extraíble, 3 = fijo (los discos duros USB se anuncian así).
            let usb = match unsafe { GetDriveTypeW(root.as_ptr()) } {
                2 => root_ready(letter),
                3 => is_usb_bus(letter),
                _ => false,
            };
            usb.then(|| PathBuf::from(format!("{letter}:\\")))
        })
        .collect()
}

#[cfg(windows)]
fn root_ready(letter: char) -> bool {
    Path::new(&format!("{letter}:\\")).read_dir().is_ok()
}

#[cfg(windows)]
fn is_usb_bus(letter: char) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{BusTypeUsb, CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    let name: Vec<u16> = format!("\\\\.\\{letter}:").encode_utf16().chain([0]).collect();
    // SAFETY: cadenas terminadas en cero y búferes del tamaño que se indica.
    unsafe {
        let h = CreateFileW(name.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut query: STORAGE_PROPERTY_QUERY = std::mem::zeroed();
        query.PropertyId = StorageDeviceProperty;
        query.QueryType = PropertyStandardQuery;
        let mut out = [0u64; 128];
        let mut read = 0;
        let ok = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            &query as *const _ as *const _,
            std::mem::size_of_val(&query) as u32,
            out.as_mut_ptr() as *mut _,
            std::mem::size_of_val(&out) as u32,
            &mut read,
            std::ptr::null_mut(),
        );
        CloseHandle(h);
        ok != 0 && (*(out.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR)).BusType == BusTypeUsb
    }
}

#[cfg(not(windows))]
fn usb_roots() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("IKM_USB_ROOT") {
        return vec![PathBuf::from(dir)];
    }
    let user = std::env::var("USER").unwrap_or_default();
    [format!("/media/{user}"), format!("/run/media/{user}")]
        .iter()
        .filter_map(|base| std::fs::read_dir(base).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

#[cfg(test)]
mod sidecar_tests {
    use super::Platform;

    #[test]
    fn el_lrc_se_guarda_al_lado_y_no_pisa_otro() {
        let dir = std::env::temp_dir().join(format!("ikm-sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let song = dir.join("cancion.mp3");
        let id = song.to_str().unwrap();
        Platform::save_sidecar(id, "[00:01.00]hola").unwrap();
        assert_eq!(Platform::sidecar(id).as_deref(), Some("[00:01.00]hola"));
        let err = Platform::save_sidecar(id, "otra").unwrap_err();
        assert!(err.contains("Ya hay"));
        assert_eq!(Platform::sidecar(id).as_deref(), Some("[00:01.00]hola"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
