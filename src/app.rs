//! Controlador: une la interfaz con el reproductor, la biblioteca y las letras.

use crate::core::queue::Repeat;
use crate::core::{lrc, matching};
use crate::download_server as ds;
use crate::importer;
use crate::library::{self, Track};
use crate::lyrics::{self, Lyrics};
use crate::platform::{Event, Platform};
use crate::settings::{self, Session, Settings};
use crate::updater::{self, Update};
use crate::{art, cover, decode, ui, AppWindow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

enum Msg {
    Library(Vec<Track>),
    Art(String, Option<art::Art>),
    Lyrics(String, Box<Option<Lyrics>>, &'static str),
    Envelope(String, Vec<f32>),
    Update(Result<Option<Update>, String>, bool),
    UpdateProgress(f32),
    UpdateReady(Result<PathBuf, String>),
    ImportInstall(f32),
    ImportTools(Result<(), String>),
    ImportUpdate(importer::Update),
    ImportDone(Result<importer::Imported, String>),
    Ds(ds::Event),
    Published(Result<(), String>),
}

/// Importación de una playlist en marcha o a medio terminar.
struct Import {
    cancel: Arc<AtomicBool>,
    busy: bool,
    /// Lo descargado, a la espera de que el escaneo vea los archivos para crear la playlist.
    pending: Option<(importer::Imported, u8)>,
}

/// Cuánto antes de apagarse empieza a bajar el volumen el temporizador (PC).
const SLEEP_FADE: Duration = Duration::from_secs(15);

/// Fracción del volumen que queda cuando faltan `left` para apagar.
fn sleep_fade_gain(left: Duration) -> f32 {
    (left.as_secs_f32() / SLEEP_FADE.as_secs_f32()).clamp(0.0, 1.0)
}

/// «Se pausará en 12 min» (se redondea hacia arriba, y al final se cuenta en segundos).
fn sleep_left_text(left: Duration) -> String {
    let s = left.as_secs();
    if s < 60 {
        format!("Se pausará en {} s", s.max(1))
    } else {
        format!("Se pausará en {} min", s.div_ceil(60))
    }
}

/// «Tu música»: cuántas canciones hay, cuántas has escuchado y las más escuchadas (solo canciones que siguen en la biblioteca).
fn stats_text(tracks: &[Track], plays: &std::collections::HashMap<String, u32>, top: usize) -> String {
    if tracks.is_empty() {
        return String::new();
    }
    let mut played: Vec<(&Track, u32)> = tracks.iter().filter_map(|t| plays.get(&t.key()).map(|&n| (t, n))).filter(|&(_, n)| n > 0).collect();
    let total: u32 = played.iter().map(|&(_, n)| n).sum();
    let secs: f64 = tracks.iter().map(|t| t.duration).sum();
    let mut out = format!("{} · {}\n", count(tracks.len(), "canción", "canciones"), library::total_time(secs));
    if played.is_empty() {
        out.push_str("Aún no hay escuchas contadas: una canción cuenta al oírla 30 s o la mitad.");
        return out;
    }
    played.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.title.cmp(&b.0.title)));
    out.push_str(&format!("{} escuchadas · {}\nLo más escuchado:", played.len(), count(total as usize, "reproducción", "reproducciones")));
    for (i, (t, n)) in played.iter().take(top).enumerate() {
        out.push_str(&format!("\n{}. {} – {} ({n})", i + 1, t.title, t.artist));
    }
    out
}

/// Origen de las letras que sincronizas tú: son las únicas que se pueden subir a LRCLIB.
const OWN_SOURCE: &str = "Sincronizada por ti";

/// Repetir un tramo de la canción: primero se marca el inicio (A), luego el final (B).
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct AbLoop {
    a: Option<f64>,
    b: Option<f64>,
}

impl AbLoop {
    /// Un toque más: marca A, luego B (al menos 1 s después) y, con ambos puestos, lo quita.
    fn press(&mut self, position: f64) {
        match (self.a, self.b) {
            (None, _) => self.a = Some(position),
            (Some(a), None) if position > a + 1.0 => self.b = Some(position),
            (Some(_), None) => self.a = Some(position),
            (Some(_), Some(_)) => *self = AbLoop::default(),
        }
    }

    /// Dónde saltar si la reproducción ya pasó del final del tramo.
    fn jump_back(&self, position: f64) -> Option<f64> {
        match (self.a, self.b) {
            (Some(a), Some(b)) if position >= b => Some(a),
            _ => None,
        }
    }

    fn label(&self) -> String {
        match (self.a, self.b) {
            (None, _) => "A–B".into(),
            (Some(a), None) => format!("A {} → B…", library::format_time(a)),
            (Some(a), Some(b)) => format!("A {} – B {} ✕", library::format_time(a), library::format_time(b)),
        }
    }
}

/// Sincronización a mano en curso: cada pulsación de «Marcar» fija el tiempo de la siguiente línea.
struct Recording {
    lines: Vec<String>,
    stamps: Vec<i64>,
}

impl Recording {
    /// Fija el tiempo de la siguiente línea. Casi nadie pulsa en el instante exacto, así que se
    /// adelanta un poco, y los tiempos nunca pueden retroceder. Devuelve `true` al marcar la última.
    fn mark(&mut self, position_ms: i64) -> bool {
        let now = (position_ms - 200).max(0);
        let at = self.stamps.last().map_or(now, |&last| now.max(last + 10));
        self.stamps.push(at);
        self.stamps.len() >= self.lines.len()
    }
}

/// Velocidades que va recorriendo el botón del reproductor.
const SPEEDS: [(f32, &str); 5] = [(1.0, "1×"), (1.25, "1.25×"), (1.5, "1.5×"), (2.0, "2×"), (0.75, "0.75×")];

struct App {
    window: slint::Weak<AppWindow>,
    platform: Platform,
    settings: Settings,
    session: Session,
    data: PathBuf,
    tracks: Vec<Track>,
    /// Texto de búsqueda de cada canción, ya normalizado (así teclear no repite el trabajo con toda la biblioteca).
    haystacks: Vec<String>,
    by_id: HashMap<String, usize>,
    shown: Vec<usize>,
    favorites: HashSet<String>,
    query: String,
    group: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    // Canción actual.
    current: Option<String>,
    was_playing: bool,
    queue_dirty: bool,
    cache: std::sync::Arc<lyrics::Cache>,
    lyrics: Option<Lyrics>,
    timeline: Vec<(usize, lrc::Line)>,
    levels: Rc<VecModel<f32>>,
    backdrop_b: bool,
    accent: (u8, u8, u8),
    // Temporizadores.
    ticks: Instant,
    last_volumes: String,
    last_volume_check: Instant,
    last_save: Instant,
    /// Posición en `SPEEDS` (no se guarda: cada vez que se abre la app vuelve a 1×).
    speed_at: usize,
    rec: Option<Recording>,
    ab: AbLoop,
    /// Segundos oyendo la canción actual (para contar una escucha al cambiar de canción).
    listened: f64,
    listen_mark: Option<Instant>,
    last_update_check: Instant,
    toast_until: Option<Instant>,
    sleep_at: Option<Instant>,
    /// El volumen está bajando por el temporizador (hay que devolverlo después).
    sleep_fading: bool,
    update: Option<Update>,
    update_file: Option<PathBuf>,
    busy_updating: bool,
    restored: bool,
    cover_for: Option<String>,
    import: Import,
    /// Servidor de descargas: solo existe mientras está encendido (o arrancando/apagándose).
    ds: Option<ds::Handle>,
    /// Cliente ligero de descargas (Android, o PC usando el servidor de otra persona).
    remote: Option<ds::Remote>,
    /// Dirección y clave con las que se creó el cliente; si cambian en Ajustes se crea otro.
    remote_sig: String,
    /// Descargas del servidor ya en disco, a la espera de que el escaneo las vea.
    ds_queue: Vec<importer::Imported>,
    pub quit: bool,
}

pub struct Controller {
    inner: Rc<RefCell<App>>,
    timer: Rc<slint::Timer>,
}

fn rows(model: Vec<ui::TrackRow>) -> ModelRc<ui::TrackRow> {
    ModelRc::new(VecModel::from(model))
}

fn count_text(n: usize) -> String {
    count(n, "canción", "canciones")
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn strings(list: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

impl App {
    fn path(&self, name: &str) -> PathBuf {
        self.data.join(name)
    }

    fn toast(&mut self, text: &str) {
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_toast(text.into());
        }
        self.toast_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn track(&self, id: &str) -> Option<&Track> {
        self.by_id.get(id).map(|&i| &self.tracks[i])
    }

    fn row(&self, t: &Track) -> ui::TrackRow {
        let subtitle = match (t.artist.as_str(), t.album.as_str()) {
            ("", "") => "Artista desconocido".to_string(),
            (a, "") | ("", a) => a.to_string(),
            (a, b) => format!("{a} · {b}"),
        };
        ui::TrackRow {
            id: t.id.as_str().into(),
            title: t.title.as_str().into(),
            subtitle: subtitle.into(),
            time: if t.duration > 0.0 { library::format_time(t.duration).into() } else { "".into() },
            favorite: self.favorites.contains(&t.key()),
            playing: self.current.as_deref() == Some(t.id.as_str()),
            usb: t.source != "local",
        }
    }

    fn refresh_list(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        let view = g.get_view();
        let query = matching::normalize(&self.query);
        let haystacks = &self.haystacks;
        let matches = |i: usize| query.is_empty() || haystacks.get(i).is_some_and(|h| matching::contains_all(h, &query));
        let group_of = |t: &Track| {
            let v = if view == 2 { &t.album } else { &t.artist };
            if v.is_empty() { "Desconocido".to_string() } else { v.clone() }
        };

        let mut groups = Vec::new();
        self.shown.clear();
        if view == 5 && self.group.is_empty() {
            groups = self
                .session
                .playlists
                .iter()
                .map(|p| ui::GroupRow { name: p.name.as_str().into(), detail: count(p.keys.len(), "canción", "canciones").into() })
                .collect();
        } else if view == 5 {
            // Una playlist: sus canciones, en el orden en que se añadieron.
            let by_key: HashMap<String, usize> = self.tracks.iter().enumerate().map(|(i, t)| (t.key(), i)).collect();
            if let Some(list) = self.session.playlists.iter().find(|p| p.name == self.group) {
                for key in &list.keys {
                    if let Some(&i) = by_key.get(key) {
                        if matches(i) {
                            self.shown.push(i);
                        }
                    }
                }
            }
        } else if (view == 2 || view == 3) && self.group.is_empty() {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for t in self.tracks.iter().enumerate().filter(|(i, _)| matches(*i)).map(|(_, t)| t) {
                *counts.entry(group_of(t)).or_default() += 1;
            }
            groups = counts
                .into_iter()
                .map(|(name, n)| ui::GroupRow { name: name.into(), detail: count(n, "canción", "canciones").into() })
                .collect();
        } else {
            for (i, t) in self.tracks.iter().enumerate() {
                let inside = match view {
                    1 => self.favorites.contains(&t.key()),
                    2 | 3 => group_of(t) == self.group,
                    4 => t.source != "local",
                    _ => true,
                };
                if inside && matches(i) {
                    self.shown.push(i);
                }
            }
            if view == 2 {
                self.shown.sort_by_key(|&i| self.tracks[i].track_no);
            } else {
                let tracks = &self.tracks;
                match self.settings.sort_mode {
                    1 => self.shown.sort_by_cached_key(|&i| matching::normalize(&tracks[i].title)),
                    2 => self.shown.sort_by_cached_key(|&i| (matching::normalize(&tracks[i].artist), matching::normalize(&tracks[i].title))),
                    3 => self.shown.sort_by_key(|&i| std::cmp::Reverse(tracks[i].modified)),
                    4 => {
                        let plays = &self.session.plays;
                        self.shown.sort_by_key(|&i| std::cmp::Reverse(plays.get(&tracks[i].key()).copied().unwrap_or(0)));
                    }
                    _ => {}
                }
            }
        }

        let title = ["Canciones", "Favoritas", "Álbumes", "Artistas", "USB", "Playlists", "Ajustes"][view.clamp(0, 6) as usize];
        g.set_heading(if self.group.is_empty() { title.into() } else { self.group.as_str().into() });
        g.set_group(self.group.as_str().into());
        g.set_sort_label(["Original", "Por título", "Por artista", "Recientes", "Más escuchadas"][self.settings.sort_mode.min(4) as usize].into());
        g.set_count(match view {
            6 => "".into(),
            5 if !groups.is_empty() => count(groups.len(), "playlist", "playlists").into(),
            _ if !groups.is_empty() => format!("{} en total", groups.len()).into(),
            _ if self.shown.is_empty() => count(0, "canción", "canciones").into(),
            _ => {
                let secs: f64 = self.shown.iter().map(|&i| self.tracks[i].duration).sum();
                format!("{} · {}", count(self.shown.len(), "canción", "canciones"), library::total_time(secs)).into()
            }
        });
        g.set_groups(ModelRc::new(VecModel::from(groups)));
        g.set_tracks(rows(self.shown.iter().map(|&i| self.row(&self.tracks[i])).collect()));
    }

    /// Marca filas (sonando / favorita) sin reconstruir la lista ni perder el scroll.
    fn mark_rows(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let model = w.global::<ui::App>().get_tracks();
        for (row, &i) in self.shown.iter().enumerate() {
            let Some(mut old) = model.row_data(row) else { continue };
            let t = &self.tracks[i];
            let playing = self.current.as_deref() == Some(t.id.as_str());
            // Sin favoritas no hace falta ni construir la clave de cada canción.
            let favorite = !self.favorites.is_empty() && self.favorites.contains(&t.key());
            if old.playing != playing || old.favorite != favorite {
                old.playing = playing;
                old.favorite = favorite;
                model.set_row_data(row, old);
            }
        }
    }

    fn refresh_queue(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let (ids, pos) = self.platform.player().queue();
        let list = ids
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                self.track(id).map(|t| {
                    let mut r = self.row(t);
                    r.playing = i == pos;
                    r
                })
            })
            .collect();
        w.global::<ui::App>().set_queue(rows(list));
        self.queue_dirty = false;
    }

    /// Avisa a la interfaz de los nombres de playlist y guarda.
    /// Guarda la playlist abierta como `.m3u8` para usarla en otros reproductores.
    #[cfg(not(target_os = "android"))]
    fn export_playlist(&mut self) {
        let group = self.group.clone();
        let Some(list) = self.session.playlists.iter().find(|p| p.name == group) else { return };
        let by_key: HashMap<String, &Track> = self.tracks.iter().map(|t| (t.key(), t)).collect();
        let found: Vec<&Track> = list.keys.iter().filter_map(|k| by_key.get(k).copied()).collect();
        if found.is_empty() {
            return self.toast("La playlist no tiene canciones disponibles");
        }
        let entries: Vec<crate::core::m3u::Entry> = found.iter().map(|t| crate::core::m3u::Entry { path: &t.id, title: &t.title, artist: &t.artist, seconds: t.duration }).collect();
        let text = crate::core::m3u::export(&group, &entries);
        let file = importer::safe_name(&group);
        let Some(path) = rfd::FileDialog::new().set_title("Guardar playlist").set_file_name(format!("{file}.m3u8")).add_filter("Playlist", &["m3u8", "m3u"]).save_file() else { return };
        match std::fs::write(&path, text) {
            Ok(()) => self.toast(&format!("Playlist guardada ({})", count_text(found.len()))),
            Err(e) => self.toast(&format!("No se pudo guardar: {e}")),
        }
    }

    /// Lee un `.m3u`/`.m3u8` y crea una playlist con las canciones que ya están en la biblioteca.
    #[cfg(not(target_os = "android"))]
    fn import_m3u(&mut self) {
        let Some(path) = rfd::FileDialog::new().set_title("Abrir playlist").add_filter("Playlist", &["m3u8", "m3u"]).pick_file() else { return };
        let bytes = match std::fs::read(&path) {
            Ok(b) if b.len() <= 4 * 1024 * 1024 => b,
            Ok(_) => return self.toast("El archivo es demasiado grande para ser una playlist"),
            Err(e) => return self.toast(&format!("No se pudo leer: {e}")),
        };
        let lines = crate::core::m3u::parse(&String::from_utf8_lossy(&bytes));
        let base = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let by_path: HashMap<String, &Track> = self.tracks.iter().map(|t| (importer::path_key(&t.id), t)).collect();
        let by_name: HashMap<&str, &Track> = self.tracks.iter().map(|t| (t.filename.as_str(), t)).collect();
        let mut keys: Vec<String> = Vec::new();
        for line in &lines {
            let p = PathBuf::from(line.replace('\\', "/"));
            let full = if p.is_absolute() { p } else { base.join(p) };
            let track = by_path
                .get(&importer::path_key(&full.to_string_lossy()))
                .copied()
                .or_else(|| full.file_name().and_then(|n| n.to_str()).and_then(|n| by_name.get(n).copied()));
            if let Some(t) = track {
                let k = t.key();
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        if keys.is_empty() {
            return self.toast("Ninguna canción de esa lista está en tu biblioteca");
        }
        let base_name: String = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Importada").chars().take(60).collect();
        let mut name = base_name.clone();
        let mut n = 2;
        while self.session.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            name = format!("{base_name} ({n})");
            n += 1;
        }
        let (found, total) = (keys.len(), lines.len());
        self.session.playlists.push(settings::Playlist { name: name.clone(), keys });
        self.playlists_changed();
        let missing = total.saturating_sub(found);
        let note = if missing > 0 { format!(" · {missing} no están en tu biblioteca") } else { String::new() };
        self.toast(&format!("Importada «{name}» ({}){note}", count_text(found)));
    }

    fn playlists_changed(&mut self) {
        if let Some(w) = self.window.upgrade() {
            let names: Vec<SharedString> = self.session.playlists.iter().map(|p| p.name.as_str().into()).collect();
            w.global::<ui::App>().set_playlist_names(ModelRc::new(VecModel::from(names)));
        }
        self.save_session();
        self.refresh_list();
    }

    /// Crea una playlist (nombre único) y devuelve su posición.
    fn create_playlist(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some(i) = self.session.playlists.iter().position(|p| p.name.eq_ignore_ascii_case(name)) {
            return Some(i);
        }
        self.session.playlists.push(settings::Playlist { name: name.chars().take(60).collect(), keys: Vec::new() });
        Some(self.session.playlists.len() - 1)
    }

    fn add_to_playlist(&mut self, id: &str, index: usize) {
        let Some(key) = self.track(id).map(Track::key) else { return };
        let Some(list) = self.session.playlists.get_mut(index) else { return };
        let name = list.name.clone();
        if list.keys.contains(&key) {
            self.toast(&format!("Ya estaba en «{name}»"));
        } else {
            list.keys.push(key);
            self.toast(&format!("Añadida a «{name}»"));
        }
        self.playlists_changed();
    }

    fn scan(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        w.global::<ui::App>().set_scanning(true);
        let known = self.tracks.iter().map(|t| (t.id.clone(), t.clone())).collect();
        let job = self.platform.scan_job(&self.settings, known);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Library(job()));
        });
    }

    fn set_library(&mut self, tracks: Vec<Track>) {
        self.haystacks = tracks.iter().map(|t| matching::normalize(&format!("{} {} {} {}", t.title, t.artist, t.album, t.filename))).collect();
        self.tracks = tracks;
        self.by_id = self.tracks.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
        self.platform.update_tracks(&self.tracks);
        self.refresh_stats();
        if !self.restored {
            self.restored = true;
            self.platform.restore(self.session.position);
            #[cfg(target_os = "android")]
            {
                let (ids, index) = self.platform.player.saved_ids();
                let wanted = ids.get(index).cloned();
                let list: Vec<&Track> = ids.iter().filter_map(|i| self.by_id.get(i).map(|&n| &self.tracks[n])).collect();
                if let Some(start) = list.iter().position(|t| Some(&t.id) == wanted.as_ref()) {
                    self.platform.player.restore_queue(&list, start, self.session.position);
                }
            }
        }
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_scanning(false);
        }
        self.queue_dirty = true;
        self.refresh_list();
    }

    fn play_list(&mut self, indices: Vec<usize>, start: usize) {
        let list: Vec<Track> = indices.iter().map(|&i| self.tracks[i].clone()).collect();
        self.platform.player().set_queue(&list, start, 0.0, true);
        self.queue_dirty = true;
    }

    /// Cuenta una escucha de la canción que acaba de dejar de sonar: al menos 30 s o la mitad de su duración.
    /// Resumen de «Tu música» en Ajustes.
    fn refresh_stats(&mut self) {
        let text = stats_text(&self.tracks, &self.session.plays, 5);
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_stats(text.into());
        }
    }

    fn count_play(&mut self) {
        let listened = std::mem::take(&mut self.listened);
        let Some(t) = self.current.as_deref().and_then(|id| self.track(id)) else { return };
        if listened >= 30.0 || (t.duration > 0.0 && listened >= t.duration * 0.5) {
            let key = t.key();
            *self.session.plays.entry(key).or_insert(0) += 1;
            self.refresh_stats();
        }
    }

    fn change_track(&mut self, id: Option<String>) {
        self.current = id.clone();
        self.lyrics = None;
        self.timeline.clear();
        self.queue_dirty = true;
        self.mark_rows();
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        g.set_lines(strings([]));
        g.set_plain("".into());
        g.set_line(-1);
        g.set_versions(strings([]));
        g.set_lyrics_source("".into());
        g.set_syncing(false);
        self.rec = None;
        self.ab = AbLoop::default();
        g.set_ab_label("A–B".into());
        g.set_recording(false);
        g.set_can_record(false);
        g.set_can_upload(false);
        g.set_can_save_lrc(false);
        let track = id.as_deref().and_then(|i| self.track(i)).cloned();
        g.set_has_track(track.is_some());
        let Some(t) = track else {
            g.set_open(false);
            return;
        };
        g.set_title(t.title.as_str().into());
        g.set_artist(if t.artist.is_empty() { "Artista desconocido".into() } else { t.artist.as_str().into() });
        g.set_is_favorite(self.favorites.contains(&t.key()));

        let tx = self.tx.clone();
        let id = t.id.clone();
        let (covers, data, for_cover) = (self.settings.online_covers, self.data.clone(), t.clone());
        std::thread::spawn(move || {
            let own = Platform::open(&id).and_then(|f| library::read_extras(f).cover).and_then(|b| art::make(&b));
            // Sin carátula propia, se busca una en Internet (si está permitido).
            let art = own.or_else(|| if covers { cover::find(&data, &for_cover).and_then(|b| art::make(&b)) } else { None });
            let _ = tx.send(Msg::Art(id, art));
        });
        self.find_lyrics(&t, None, false);
    }

    /// `hear`: reconocer la canción por su sonido antes que nada (botón «Reconocer»).
    fn find_lyrics(&mut self, t: &Track, manual: Option<String>, hear: bool) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        g.set_lyrics_status("Buscando la letra…".into());
        g.set_lyrics_searching(true);
        let (tx, cache) = (self.tx.clone(), self.cache.clone());
        let t = t.clone();
        let (online, netease, lyrica_url) = (self.settings.online_lyrics, self.settings.netease, self.settings.lyrica_url.trim().to_string());
        let acoustid = match self.settings.acoustid_key.trim() {
            "" => crate::lyrics::fingerprint::DEFAULT_KEY.to_string(),
            own => own.to_string(),
        };
        std::thread::spawn(move || {
            let key = t.key();
            let send = |l: Option<Lyrics>, status: &'static str| {
                let _ = tx.send(Msg::Lyrics(t.id.clone(), Box::new(l), status));
            };
            if manual.is_none() && !hear {
                if let Some(saved) = cache.load(&key) {
                    let empty = saved.versions.is_empty();
                    send((!empty).then_some(saved), if empty { "No hay letra para esta canción" } else { "" });
                    return;
                }
                // Primero lo que venga con el archivo.
                let local = Platform::sidecar(&t.id).or_else(|| Platform::open(&t.id).and_then(|f| library::read_extras(f).lyrics));
                if let Some(text) = local {
                    let synced = lrc::parse(&text);
                    let full = synced.len() >= 4;
                    send(Some(Lyrics::local(synced, text, t.duration)), "");
                    if full {
                        return;
                    }
                }
            }
            if !online {
                send(None, "La búsqueda en Internet está desactivada");
                return;
            }
            let run_as = |manual: Option<String>| {
                lyrics::search(&lyrics::Request {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    filename: t.filename.clone(),
                    duration: t.duration,
                    manual,
                    allow_netease: netease,
                    lyrica_url: lyrica_url.clone(),
                })
            };
            let run = || run_as(manual.clone());
            let mut outcome = if hear { lyrics::Outcome::NotFound } else { run() };
            // Sin conexión (wifi que tarda en volver, por ejemplo): reintenta sola.
            for _ in 0..3 {
                if !matches!(outcome, lyrics::Outcome::Offline) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(15));
                outcome = run();
            }
            // Si no hay letra, la coincidencia es floja o hay varias canciones con ese título, reconocer la canción
            // por cómo suena y buscar con el nombre verdadero.
            let weak = match &outcome {
                lyrics::Outcome::NotFound => true,
                lyrics::Outcome::Found(l) => l.versions.first().is_none_or(|v| v.score < 0.8) || l.ambiguous(),
                lyrics::Outcome::Offline => false,
            };
            // Sin artista en el archivo y con una letra de un artista que no aparece en su nombre, no hay
            // forma de saber si es la canción correcta: una sola consulta de huella lo confirma.
            let unverified = t.artist.trim().is_empty()
                && match &outcome {
                    lyrics::Outcome::Found(l) => l.versions.first().is_some_and(|v| {
                        let (name, artist) = (matching::normalize(&t.filename), matching::normalize(&v.artist));
                        !artist.is_empty() && !artist.split_whitespace().any(|w| w.chars().count() >= 3 && name.contains(w))
                    }),
                    _ => false,
                };
            if (weak || unverified) && manual.is_none() && !acoustid.is_empty() {
                let ext = t.filename.rsplit_once('.').map(|x| x.1).unwrap_or("").to_string();
                let heard = Platform::open(&t.id)
                    .and_then(|f| lyrics::fingerprint::print(f, &ext))
                    .and_then(|p| lyrics::fingerprint::lookup(&acoustid, &p, weak).ok().flatten());
                if let Some((title, artist)) = heard {
                    if let lyrics::Outcome::Found(l) = run_as(Some(format!("{artist} - {title}"))) {
                        outcome = lyrics::Outcome::Found(l);
                    }
                }
            }
            if hear && matches!(outcome, lyrics::Outcome::NotFound) {
                // No se pudo reconocer: al menos, la búsqueda normal por el nombre.
                outcome = run();
            }
            match outcome {
                lyrics::Outcome::Found(mut l) => {
                    if manual.is_some() {
                        l.keep_order();
                    }
                    cache.save(&key, &l);
                    send(Some(l), "");
                }
                lyrics::Outcome::NotFound => {
                    cache.save_miss(&key);
                    send(None, "No encontré la letra. Prueba con «Buscar»");
                }
                lyrics::Outcome::Offline => send(None, "Sin conexión: no se pudo buscar la letra"),
            }
        });
    }

    /// Sin carátula, la canción que identificó la letra (artista y título verdaderos) sirve para buscarla.
    fn cover_from_lyrics(&mut self, id: &str) {
        if !self.settings.online_covers || self.cover_for.as_deref() == Some(id) {
            return;
        }
        let Some(v) = self.lyrics.as_ref().and_then(|l| l.current()).filter(|v| v.score >= 0.8 && !v.artist.is_empty()) else { return };
        let Some(t) = self.track(id).cloned() else { return };
        // La clave del archivo no cambia: la carátula queda guardada para esa canción.
        let (title, artist) = (v.title.clone(), v.artist.clone());
        let (tx, data) = (self.tx.clone(), self.data.clone());
        let id = id.to_string();
        std::thread::spawn(move || {
            let art = cover::find_as(&data, &t, &title, &artist).and_then(|b| art::make(&b));
            if art.is_some() {
                let _ = tx.send(Msg::Art(id, art));
            }
        });
    }

    fn import_tools(&self) -> importer::Tools {
        importer::Tools::new(&self.data)
    }

    fn set_import_status(&self, status: &str, progress: f32) {
        if let Some(w) = self.window.upgrade() {
            let g = w.global::<ui::App>();
            g.set_import_status(status.into());
            g.set_import_progress(progress);
        }
    }

    /// Carpeta donde caen las importaciones: dentro de una carpeta de música para que se escanee sola.
    fn import_root(&mut self) -> PathBuf {
        if let Some(first) = self.settings.folders.first() {
            return PathBuf::from(first).join("Importadas");
        }
        let root = self.data.join("importadas");
        self.settings.folders.push(root.to_string_lossy().into_owned());
        self.save_settings();
        self.apply_settings();
        root
    }

    fn start_import(&mut self, input: &str) {
        if self.import.busy {
            return;
        }
        let (source, url) = match importer::detect(input) {
            Ok(x) => x,
            Err(e) => return self.set_import_status(&e, -1.0),
        };
        if !self.import_tools().ready() {
            if let Some(w) = self.window.upgrade() {
                w.global::<ui::App>().set_import_tools(0);
            }
            return self.set_import_status("Primero descarga las herramientas.", -1.0);
        }
        if let Some(w) = self.window.upgrade() {
            let typed = w.global::<ui::App>().get_import_cookies().trim().trim_matches('"').to_string();
            if typed != self.settings.import_cookies {
                self.settings.import_cookies = typed;
                self.save_settings();
            }
        }
        let cookies = Some(self.settings.import_cookies.clone())
            .filter(|c| !c.is_empty())
            .map(PathBuf::from);
        if cookies.as_ref().is_some_and(|c| !c.is_file()) {
            return self.set_import_status("No encuentro el archivo de cookies. Revisa la ruta o déjala vacía.", -1.0);
        }
        let req = importer::Request { source, url, cookies, out_root: self.import_root() };
        self.import.busy = true;
        self.import.cancel = Arc::new(AtomicBool::new(false));
        if let Some(w) = self.window.upgrade() {
            let g = w.global::<ui::App>();
            g.set_import_busy(true);
            g.set_import_log("".into());
        }
        self.set_import_status(&format!("Empezando con {}…", source.label()), -1.0);
        let (tx, data, cancel) = (self.tx.clone(), self.data.clone(), self.import.cancel.clone());
        std::thread::spawn(move || {
            let tools = importer::Tools::new(&data);
            let progress = tx.clone();
            let result = importer::run(&tools, &req, &cancel, &mut |u| {
                let _ = progress.send(Msg::ImportUpdate(u));
            });
            let _ = tx.send(Msg::ImportDone(result));
        });
    }

    // ───────────── Servidor de descargas ─────────────

    fn ds_credentials(&self) -> ds::models::Credentials {
        let s = &self.settings;
        ds::models::Credentials { netlify_url: s.ds_netlify_url.clone(), api_key: s.ds_api_key.clone(), bridge_secret: s.ds_bridge_secret.clone(), register_key: s.ds_register_key.clone() }
    }

    fn ds_message(&self, text: &str) {
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_ds_message(text.into());
        }
    }

    /// Guarda lo escrito en las cajas de conexión (aunque no se haya dado a Intro).
    fn ds_sync_settings(&mut self) {
        if self.ds.is_some() {
            return;
        }
        if let Some(w) = self.window.upgrade() {
            let g = w.global::<ui::App>();
            self.settings.ds_netlify_url = g.get_ds_netlify_url().trim().to_string();
            self.settings.ds_api_key = g.get_ds_api_key().trim().to_string();
            self.save_settings();
        }
    }

    /// El cliente ligero, creado la primera vez que hace falta (con la dirección y la clave de Ajustes).
    fn ds_remote(&mut self) -> Option<&ds::Remote> {
        self.ds_sync_settings();
        let sig = format!("{}\n{}", self.settings.ds_netlify_url, self.settings.ds_api_key);
        if self.remote.as_ref().is_some_and(ds::Remote::finished) || self.remote_sig != sig {
            // Cerrar el cliente viejo puede tardar (espera a su descarga): se hace aparte para no parar la interfaz.
            if let Some(old) = self.remote.take() {
                std::thread::spawn(move || drop(old));
            }
        }
        if self.remote.is_none() {
            #[cfg(target_os = "android")]
            let out_root = self.data.join("descargas");
            #[cfg(not(target_os = "android"))]
            let out_root = self.import_root();
            let cfg = ds::RemoteConfig { netlify_url: self.settings.ds_netlify_url.clone(), api_key: self.settings.ds_api_key.clone(), out_root };
            let tx = std::sync::Mutex::new(self.tx.clone());
            let emit: Arc<dyn Fn(ds::Event) + Send + Sync> = Arc::new(move |e| {
                // En Android las canciones llegan a una carpeta privada: se pasan a la música (MediaStore) aquí,
                // en el hilo del cliente, para no parar la interfaz.
                #[cfg(target_os = "android")]
                let e = match e {
                    ds::Event::Imported { job, result: Ok(imp) } => ds::Event::Imported { job, result: store_downloads(imp) },
                    other => other,
                };
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send(Msg::Ds(e));
                }
            });
            match ds::Remote::start(cfg, emit) {
                Ok(r) => {
                    self.remote = Some(r);
                    self.remote_sig = sig;
                }
                Err(e) => {
                    self.ds_message(&e);
                    return None;
                }
            }
        }
        self.remote.as_ref()
    }

    fn ds_search(&mut self, query: &str) {
        let query = query.trim().to_string();
        if query.is_empty() {
            return self.ds_message("Escribe el título o el artista que buscas.");
        }
        if let Some(r) = self.ds_remote() {
            r.search(&query);
            if let Some(w) = self.window.upgrade() {
                w.global::<ui::App>().set_ds_searching(true);
            }
            self.ds_message("Buscando en Spotify…");
        }
    }

    /// Una canción, álbum o playlist: si este PC lleva el servidor encendido se usa; si no, el del cliente.
    fn ds_submit_url(&mut self, url: &str) {
        let url = url.trim().to_string();
        if url.is_empty() {
            return;
        }
        let online = self.window.upgrade().is_some_and(|w| w.global::<ui::App>().get_ds_phase() == 2);
        if let (true, Some(h)) = (online, &self.ds) {
            return h.submit(&url);
        }
        if let Some(r) = self.ds_remote() {
            r.submit(&url);
            self.ds_message("Pedido enviado. Se baja de una en una.");
        }
    }

    fn ds_start(&mut self) {
        if self.ds.as_ref().is_some_and(|h| !h.finished()) {
            return;
        }
        if importer::Tools::platform().is_none() {
            return self.ds_message("El servidor de descargas solo funciona en Windows y Linux de 64 bits.");
        }
        self.ds = None;
        let cookies = Some(self.settings.import_cookies.clone()).filter(|c| !c.is_empty()).map(PathBuf::from).filter(|p| p.is_file());
        let cfg = ds::Config {
            creds: self.ds_credentials(),
            tools_dir: self.import_tools().dir().to_path_buf(),
            out_root: self.import_root(),
            cookies,
            max_jobs: 2,
            extra_env: Vec::new(),
            launch: None,
        };
        let tx = std::sync::Mutex::new(self.tx.clone());
        let emit: Arc<dyn Fn(ds::Event) + Send + Sync> = Arc::new(move |e| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(Msg::Ds(e));
            }
        });
        match ds::Handle::start(cfg, emit) {
            Ok(h) => {
                self.ds = Some(h);
                self.ds_message("Arrancando: puente local, túnel y comprobación con Netlify…");
            }
            Err(e) => self.ds_message(&e),
        }
    }

    fn ds_event(&mut self, e: ds::Event) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        match e {
            ds::Event::Phase { phase, error } => {
                g.set_ds_phase(phase.code());
                match phase {
                    ds::Phase::Starting => self.ds_message("Arrancando: puente local, túnel y comprobación con Netlify…"),
                    ds::Phase::Online => self.ds_message("Servidor encendido. Ya puedes pegar una playlist."),
                    ds::Phase::Stopping => self.ds_message("Apagando: cancelando trabajos, cerrando el túnel y el puente…"),
                    ds::Phase::Offline => {
                        // Apagado del todo: ni proceso, ni hilo, ni estado que consultar.
                        self.ds = None;
                        g.set_ds_tunnel("".into());
                        g.set_ds_spotdl("".into());
                        g.set_ds_yubal("".into());
                        g.set_ds_ffmpeg("".into());
                        g.set_ds_uptime("".into());
                        g.set_ds_public_url("".into());
                        g.set_ds_active(0);
                        g.set_ds_pending(0);
                        g.set_ds_jobs(ModelRc::new(VecModel::from(Vec::<ui::DsJob>::new())));
                        self.ds_message(&error.unwrap_or_else(|| "Servidor apagado. Tu ordenador no ofrece nada.".into()));
                    }
                }
            }
            ds::Event::Status { local, uptime } => {
                let tool = |n: &str| match local.tools.get(n).map(String::as_str) {
                    Some("ok") => "disponible".to_string(),
                    Some("missing") => "falta".to_string(),
                    Some(other) => other.to_string(),
                    None => "—".to_string(),
                };
                let tunnel = match local.tunnel.state.as_str() {
                    "running" => "conectado",
                    "starting" => "abriéndose",
                    "disabled" => "desactivado",
                    _ => "cerrado",
                };
                g.set_ds_tunnel(tunnel.into());
                g.set_ds_spotdl(tool("spotdl").into());
                g.set_ds_yubal(tool("yubal").into());
                g.set_ds_ffmpeg(tool("ffmpeg").into());
                g.set_ds_active(local.active as i32);
                g.set_ds_pending(local.pending as i32);
                g.set_ds_uptime(uptime.map(ds::state::format_uptime).unwrap_or_default().into());
                g.set_ds_public_url(local.public_url.as_str().into());
            }
            ds::Event::Jobs(jobs) => {
                let rows: Vec<ui::DsJob> = jobs
                    .iter()
                    .map(|j| {
                        let status = match j.status.as_str() {
                            "QUEUED" => "EN COLA",
                            "PROCESSING" => "DESCARGANDO",
                            "COMPLETED" => "LISTA",
                            "FAILED" => "FALLÓ",
                            "CANCELLED" => "CANCELADA",
                            o => o,
                        };
                        let detail = match (&j.error, j.status.as_str()) {
                            (Some(e), _) => e.clone(),
                            (None, "COMPLETED") => format!("{} descargadas", j.processed),
                            _ if j.total > 0 => format!("{} de {} · {} pendientes", j.processed, j.total, j.pending),
                            _ => "Leyendo la playlist…".into(),
                        };
                        ui::DsJob {
                            id: j.id.as_str().into(),
                            name: if j.name.is_empty() { j.url.as_str().into() } else { j.name.as_str().into() },
                            status: status.into(),
                            detail: detail.into(),
                            progress: j.progress as f32 / 100.0,
                            active: !j.finished(),
                        }
                    })
                    .collect();
                g.set_ds_jobs(ModelRc::new(VecModel::from(rows)));
            }
            ds::Event::Imported { job, result } => match result {
                Ok(imp) => {
                    if imp.files.len() < job.files.len() {
                        let missing = job.files.len() - imp.files.len();
                        self.ds_message(&format!("«{}»: se bajaron {} de {}; {missing} fallaron por la conexión. Vuelve a pulsar «Bajar enlace» para completar.", job.name, imp.files.len(), job.files.len()));
                    }
                    if self.import.pending.is_none() {
                        self.import.pending = Some((imp, 0));
                        self.scan();
                    } else {
                        self.ds_queue.push(imp);
                    }
                }
                Err(e) => {
                    self.ds_message(&format!("«{}»: {e}", job.name));
                    self.toast("No se pudo importar la descarga");
                }
            },
            ds::Event::Results(hits) => {
                g.set_ds_searching(false);
                let rows: Vec<ui::DsHit> = hits
                    .iter()
                    .map(|h| {
                        let secs = h.duration_ms / 1000;
                        let detail = [h.artist.as_str(), h.album.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                        ui::DsHit { title: h.title.as_str().into(), artist: h.artist.as_str().into(), detail: format!("{detail}  {}:{:02}", secs / 60, secs % 60).trim().into(), url: h.url.as_str().into() }
                    })
                    .collect();
                self.ds_message(if rows.is_empty() { "No hay resultados." } else { "Toca «Bajar» en la canción que quieras." });
                g.set_ds_results(ModelRc::new(VecModel::from(rows)));
            }
            ds::Event::Note(n) => {
                g.set_ds_searching(false);
                self.ds_message(&n);
            }
        }
    }

    /// Cuando el escaneo ya ve los archivos descargados, crea la playlist con su orden.
    fn finish_import(&mut self) {
        let Some((imp, tries)) = self.import.pending.take() else { return };
        let ids: HashMap<String, &Track> = self.tracks.iter().map(|t| (importer::path_key(&t.id), t)).collect();
        // En Android las canciones se guardan en MediaStore y solo se conoce su nombre de archivo.
        #[cfg(target_os = "android")]
        let by_name: HashMap<&str, &Track> = self.tracks.iter().map(|t| (t.filename.as_str(), t)).collect();
        let keys: Vec<String> = imp
            .files
            .iter()
            .filter_map(|f| {
                let found = ids.get(&importer::path_key(&f.to_string_lossy())).copied();
                #[cfg(target_os = "android")]
                let found = found.or_else(|| f.file_name().and_then(|n| n.to_str()).and_then(|n| by_name.get(n).copied()));
                found.map(|t| t.key())
            })
            .collect();
        if keys.is_empty() && tries < 2 {
            self.import.pending = Some((imp, tries + 1));
            self.scan();
            return;
        }
        if keys.is_empty() {
            self.set_import_status("Se descargó, pero la biblioteca no encontró las canciones. Revisa tus carpetas de música.", -1.0);
            return;
        }
        // Una canción suelta no necesita una playlist propia.
        if imp.total <= 1 && keys.len() == 1 {
            let title: String = imp.name.chars().take(60).collect();
            self.set_import_status(&format!("Descargada: «{title}»"), 1.0);
            self.toast(&format!("Descargada «{title}»"));
            return;
        }
        let base: String = imp.name.chars().take(60).collect();
        let mut name = base.clone();
        let mut n = 2;
        while self.session.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            name = format!("{base} ({n})");
            n += 1;
        }
        let count = keys.len();
        self.session.playlists.push(settings::Playlist { name: name.clone(), keys });
        self.playlists_changed();
        let missing = imp.total.saturating_sub(count);
        let note = if missing > 0 { format!(" · {missing} no se pudieron descargar") } else { String::new() };
        self.set_import_status(&format!("Listo: «{name}» con {}{note}", count_text(count)), 1.0);
        self.toast(&format!("Importada «{name}» ({})", count_text(count)));
    }

    fn duration(&mut self) -> f64 {
        self.platform.player().state().duration
    }

    /// Vuelca la letra elegida en la interfaz.
    fn show_lyrics(&mut self) {
        let duration = self.duration();
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        let Some(l) = &self.lyrics else { return };
        self.timeline = l.timeline(duration);
        let Some(v) = l.current() else { return };
        g.set_lines(strings(self.timeline.iter().map(|x| x.1.text.clone())));
        g.set_plain(if v.instrumental { "♪ Instrumental".into() } else if v.synced.is_empty() { v.plain.as_str().into() } else { "".into() });
        let note = if !l.anchors.is_empty() {
            " · ajustada a mano"
        } else if l.auto_aligned {
            " · cuadrada con el audio"
        } else if v.length == matching::Length::Cut && !v.synced.is_empty() {
            " · tu archivo parece recortado: usa Sincronizar"
        } else if v.synced.is_empty() {
            " · sin tiempos"
        } else {
            ""
        };
        g.set_lyrics_source(format!("{}{note}", v.source).into());
        g.set_can_record(v.synced.is_empty() && !v.instrumental && v.plain.lines().any(|l| !l.trim().is_empty()));
        g.set_can_upload(v.source == OWN_SOURCE && !v.synced.is_empty());
        g.set_can_save_lrc(Platform::CAN_SAVE_SIDECAR && !v.synced.is_empty() && v.source != "Del archivo");
        g.set_version_index(l.chosen as i32);
        g.set_versions(strings(l.versions.iter().map(|v| {
            let kind = if v.synced.is_empty() { "texto" } else { "sincronizada" };
            if v.duration > 0.0 {
                format!("{} – {} · {} · {kind}", v.artist, v.title, library::format_time(v.duration))
            } else {
                format!("{} – {} · {} · {kind}", v.artist, v.title, v.source)
            }
        })));
    }

    /// Devuelve el volumen elegido si el temporizador lo había bajado.
    fn restore_volume(&mut self) {
        if std::mem::take(&mut self.sleep_fading) {
            let v = self.settings.volume;
            self.platform.player().set_volume(v);
        }
    }

    /// Pone en pantalla lo que toca marcar ahora.
    fn show_recording(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        let Some(r) = &self.rec else { return };
        let done = r.stamps.len();
        g.set_rec_prev(if done > 0 { r.lines[done - 1].as_str().into() } else { "".into() });
        g.set_rec_next(r.lines.get(done).map(|s| s.as_str()).unwrap_or("").into());
        g.set_rec_count(format!("{done} de {}", r.lines.len()).into());
    }

    /// Termina la sincronización a mano: la letra con tus tiempos pasa a ser la elegida.
    fn finish_recording(&mut self) {
        let Some(r) = self.rec.take() else { return };
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_recording(false);
        }
        let Some(t) = self.current.as_deref().and_then(|i| self.track(i)).cloned() else { return };
        let synced: Vec<lrc::Line> = r.lines.iter().zip(&r.stamps).map(|(text, &ms)| lrc::Line { ms, text: text.clone() }).collect();
        let l = self.lyrics.get_or_insert_with(Lyrics::default);
        l.versions.push(lyrics::Version {
            title: t.title.clone(),
            artist: t.artist.clone(),
            source: OWN_SOURCE.into(),
            duration: t.duration,
            length: matching::Length::Exact,
            score: 1.0,
            plain: r.lines.join("\n"),
            synced,
            instrumental: false,
        });
        l.chosen = l.versions.len() - 1;
        l.offset_ms = 0;
        l.anchors.clear();
        l.auto_aligned = false;
        l.keep_order();
        self.save_lyrics();
        self.show_lyrics();
        self.toast("Letra sincronizada. Puedes subirla a LRCLIB");
    }

    fn save_lyrics(&mut self) {
        if let (Some(l), Some(id)) = (&self.lyrics, &self.current) {
            if let Some(t) = self.track(id) {
                self.cache.save(&t.key(), l);
            }
        }
    }

    /// Si el archivo no dura lo mismo que la letra, analiza el audio.
    fn maybe_align(&mut self) {
        let Some(l) = &self.lyrics else { return };
        let Some(v) = l.current() else { return };
        let skip = v.synced.is_empty() || v.length == matching::Length::Exact || l.auto_aligned || !l.anchors.is_empty() || l.offset_ms != 0;
        if skip && !l.ambiguous() {
            return;
        }
        let Some(t) = self.current.as_deref().and_then(|i| self.track(i)) else { return };
        let (tx, id, name) = (self.tx.clone(), t.id.clone(), t.filename.clone());
        std::thread::spawn(move || {
            let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
            let envelope = Platform::open(&id).map(|f| decode::envelope(f, ext)).unwrap_or_default();
            let _ = tx.send(Msg::Envelope(id, envelope));
        });
    }

    fn check_update(&mut self, manual: bool) {
        self.last_update_check = Instant::now();
        let (tx, devbuilds) = (self.tx.clone(), self.settings.devbuilds);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Update(updater::check(devbuilds), manual));
        });
    }

    fn download_update(&mut self) {
        let Some(u) = self.update.clone() else { return };
        if self.busy_updating {
            return;
        }
        self.busy_updating = true;
        if let Some(w) = self.window.upgrade() {
            w.global::<ui::App>().set_update_state(2);
        }
        let (tx, dir) = (self.tx.clone(), self.path("actualizacion"));
        std::thread::spawn(move || {
            let progress = tx.clone();
            let r = updater::download(&u, &dir, move |p| {
                let _ = progress.send(Msg::UpdateProgress(p));
            });
            let _ = tx.send(Msg::UpdateReady(r));
        });
    }

    fn install_update(&mut self) {
        let Some(file) = self.update_file.clone() else { return self.download_update() };
        self.save_session();
        match self.platform.install(&file, true) {
            Ok(true) => self.quit = true,
            Ok(false) => {}
            Err(e) => self.toast(&e),
        }
    }

    fn save_session(&mut self) {
        self.session.position = self.platform.player().state().position;
        self.platform.save_into(&mut self.session);
        self.session.favorites = self.favorites.iter().cloned().collect();
        settings::save(&self.path("sesion.json"), &self.session);
        self.last_save = Instant::now();
    }

    fn apply_settings(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        let s = &self.settings;
        g.set_folders(strings(s.folders.clone()));
        g.set_online_lyrics(s.online_lyrics);
        g.set_online_covers(s.online_covers);
        g.set_netease(s.netease);
        g.set_lyrica_url(s.lyrica_url.as_str().into());
        g.set_acoustid_key(s.acoustid_key.as_str().into());
        g.set_import_cookies(s.import_cookies.as_str().into());
        g.set_ds_netlify_url(s.ds_netlify_url.as_str().into());
        g.set_ds_api_key(s.ds_api_key.as_str().into());
        g.set_ds_bridge_secret(s.ds_bridge_secret.as_str().into());
        g.set_ds_register_key(s.ds_register_key.as_str().into());
        let names: Vec<SharedString> = self.session.playlists.iter().map(|p| p.name.as_str().into()).collect();
        g.set_playlist_names(ModelRc::new(VecModel::from(names)));
        g.set_karaoke(s.karaoke);
        g.set_lyric_size(s.lyric_size.into());
        g.set_skip_silence(s.skip_silence);
        g.set_gpu(s.gpu);
        g.set_animations(s.animations);
        g.set_close_to_tray(s.close_to_tray);
        g.set_auto_update(s.auto_update);
        g.set_devbuilds(s.devbuilds);
        g.set_accent_from_cover(s.accent_from_cover);
        g.set_volume(s.volume);
        g.set_eq(ModelRc::new(VecModel::from(s.eq.to_vec())));
        w.global::<ui::Theme>().set_motion(s.animations);
        self.paint_accent();
    }

    fn paint_accent(&self) {
        let Some(w) = self.window.upgrade() else { return };
        let (r, g, b) = if self.settings.accent_from_cover { self.accent } else { (124, 108, 255) };
        w.global::<ui::Theme>().set_accent(slint::Color::from_rgb_u8(r, g, b));
    }

    fn save_settings(&mut self) {
        settings::save(&self.path("ajustes.json"), &self.settings);
    }

    fn handle(&mut self, msg: Msg) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        match msg {
            Msg::ImportInstall(p) => {
                g.set_import_status(format!("Descargando herramientas… {} %", (p * 100.0).round() as i32).into());
                g.set_import_progress(p);
            }
            Msg::ImportTools(r) => match r {
                Ok(()) => {
                    g.set_import_tools(2);
                    self.set_import_status("Listo. Pega la dirección de tu playlist.", -1.0);
                }
                Err(e) => {
                    g.set_import_tools(0);
                    self.set_import_status(&e, -1.0);
                }
            },
            Msg::ImportUpdate(u) => match u {
                importer::Update::Status(s) => g.set_import_status(s.into()),
                importer::Update::Progress { done, total } => {
                    g.set_import_progress(if total == 0 { -1.0 } else { done as f32 / total as f32 });
                    g.set_import_status(format!("Descargando… {done} de {total}").into());
                }
                importer::Update::Log(l) => g.set_import_log(l.chars().take(140).collect::<String>().into()),
            },
            Msg::Ds(e) => self.ds_event(e),
            Msg::ImportDone(r) => {
                self.import.busy = false;
                g.set_import_busy(false);
                g.set_import_log("".into());
                match r {
                    Ok(imp) => {
                        self.set_import_status("Añadiendo a tu biblioteca…", 1.0);
                        self.import.pending = Some((imp, 0));
                        self.scan();
                    }
                    Err(e) => self.set_import_status(&e, -1.0),
                }
            }
            Msg::Library(t) => {
                // La biblioteca se recuerda: la próxima vez la lista sale al instante y solo se leen
                // las etiquetas de los archivos nuevos o cambiados.
                let local: Vec<&Track> = t.iter().filter(|x| x.source == "local").collect();
                settings::save(&self.path("biblioteca.json"), &local);
                self.set_library(t);
                self.finish_import();
                if self.import.pending.is_none() {
                    if let Some(next) = self.ds_queue.pop() {
                        self.import.pending = Some((next, 0));
                        self.scan();
                    }
                }
            }
            Msg::Art(id, art) => {
                if self.current.as_ref() != Some(&id) {
                    return;
                }
                // Una carátula ya puesta (la de la letra) no se borra porque la otra búsqueda llegue sin nada.
                if art.is_none() && self.cover_for.as_deref() == Some(id.as_str()) {
                    return;
                }
                self.cover_for = art.is_some().then(|| id.clone());
                g.set_has_cover(art.is_some());
                let (backdrop, accent) = match art {
                    Some(a) => {
                        g.set_cover(slint::Image::from_rgba8(a.cover));
                        (slint::Image::from_rgba8(a.backdrop), a.accent)
                    }
                    None => (slint::Image::default(), (124, 108, 255)),
                };
                // Dos capas que se funden: transición suave sin desenfoque en vivo.
                self.backdrop_b = !self.backdrop_b;
                if self.backdrop_b {
                    g.set_backdrop_b(backdrop);
                } else {
                    g.set_backdrop_a(backdrop);
                }
                g.set_backdrop_front_b(self.backdrop_b);
                self.accent = accent;
                self.paint_accent();
            }
            Msg::Lyrics(id, lyrics, status) => {
                if self.current.as_ref() != Some(&id) {
                    return;
                }
                g.set_lyrics_searching(false);
                if !status.is_empty() {
                    g.set_lyrics_status(status.into());
                }
                if let Some(l) = *lyrics {
                    self.lyrics = Some(l);
                    self.show_lyrics();
                    self.maybe_align();
                    self.cover_from_lyrics(&id);
                }
            }
            Msg::Published(result) => match result {
                Ok(()) => self.toast("Letra subida a LRCLIB. ¡Gracias!"),
                Err(e) => self.toast(&e),
            },
            Msg::Envelope(id, envelope) => {
                if self.current.as_ref() != Some(&id) {
                    return;
                }
                if let Some(l) = self.lyrics.as_mut() {
                    // Si hay letras de canciones distintas, que decida cuál es la que canta la voz.
                    let picked = l.ambiguous() && l.pick_by_audio(&envelope);
                    if l.auto_align(&envelope) || picked {
                        self.save_lyrics();
                        self.show_lyrics();
                    }
                }
            }
            Msg::Update(result, manual) => match result {
                Ok(Some(u)) => {
                    if !manual && u.version == self.settings.skipped_version {
                        return;
                    }
                    g.set_update_version(u.version.as_str().into());
                    g.set_update_notes(u.notes.as_str().into());
                    g.set_update_state(1);
                    // Las devbuild solo se avisan: instalarlas es decisión tuya.
                    let automatic = self.settings.auto_update && !u.devbuild;
                    self.update = Some(u);
                    self.update_file = None;
                    if automatic {
                        self.download_update();
                    }
                }
                Ok(None) if manual => self.toast("Ya tienes la última versión"),
                Err(e) if manual => self.toast(&format!("No se pudo comprobar: {e}")),
                _ => {}
            },
            Msg::UpdateProgress(p) => g.set_update_progress(p),
            Msg::UpdateReady(r) => {
                self.busy_updating = false;
                match r {
                    Ok(path) => {
                        self.update_file = Some(path);
                        g.set_update_state(3);
                    }
                    Err(e) => {
                        g.set_update_state(1);
                        self.toast(&e);
                    }
                }
            }
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Folder(f) => {
                if !self.settings.folders.contains(&f) {
                    self.settings.folders.push(f);
                    self.save_settings();
                    self.apply_settings();
                }
                self.scan();
            }
            Event::Toggle => self.platform.player().toggle(),
            Event::Play => self.platform.player().play(),
            Event::Pause => self.platform.player().pause(),
            Event::Next => self.platform.player().next(),
            Event::Prev => self.platform.player().prev(),
            Event::Seek(s) => self.platform.player().seek(s),
            Event::Show => {
                if let Some(w) = self.window.upgrade() {
                    let _ = w.show();
                    w.window().set_minimized(false);
                }
            }
            Event::Quit => self.quit = true,
            Event::Rescan => self.scan(),
            Event::Back => self.back(),
        }
    }

    /// Cierra lo que esté abierto; en la raíz (Android) deja la música sonando.
    fn back(&mut self) {
        let Some(w) = self.window.upgrade() else { return };
        let g = w.global::<ui::App>();
        if g.get_import_open() {
            if !g.get_import_busy() && g.get_import_tools() != 1 {
                g.set_import_open(false);
            }
        } else if g.get_open() {
            g.set_open(false);
        } else if !self.group.is_empty() {
            self.group.clear();
            self.refresh_list();
        } else if g.get_view() != 0 {
            g.set_view(0);
            self.refresh_list();
        } else {
            #[cfg(target_os = "android")]
            crate::platform::call("background", "");
        }
    }

    /// Latido del programa. Devuelve cada cuánto conviene volver a llamarlo.
    fn tick(&mut self) -> Duration {
        let Some(w) = self.window.upgrade() else { return Duration::from_millis(500) };
        let g = w.global::<ui::App>();
        let now = Instant::now();
        let visible = w.window().is_visible() && !w.window().is_minimized();

        self.platform.init_media(w.window());
        for e in self.platform.events() {
            self.event(e);
        }
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        self.platform.tick();

        let state = self.platform.player().state();
        let changed = state.id != self.current;
        if !changed && state.playing {
            if let Some(back) = self.ab.jump_back(state.position) {
                self.platform.player().seek(back);
            }
        }
        if state.playing {
            if let Some(t0) = self.listen_mark {
                self.listened += now.duration_since(t0).as_secs_f64().min(2.0);
            }
            self.listen_mark = Some(now);
        } else {
            self.listen_mark = None;
        }
        if changed {
            self.count_play();
            self.change_track(state.id.clone());
            // «Al acabar»: ya paró en la siguiente canción, así que el temporizador se apaga.
            if !state.playing && g.get_sleep() == -1 {
                self.platform.set_sleep(0);
                g.set_sleep(0);
            }
        }
        if changed || state.playing != self.was_playing || now.duration_since(self.ticks) > Duration::from_secs(5) {
            self.was_playing = state.playing;
            self.ticks = now;
            let track = state.id.as_deref().and_then(|i| self.track(i)).cloned();
            self.platform.publish(track.as_ref(), &state);
        }

        let left_text = self.sleep_at.filter(|&t| now < t).map(|t| sleep_left_text(t.duration_since(now))).unwrap_or_default();
        if left_text != g.get_sleep_left().as_str() {
            g.set_sleep_left(left_text.into());
        }
        // En PC el volumen baja poco a poco en los últimos segundos antes de pausar.
        if let Some(t) = self.sleep_at.filter(|&t| now < t) {
            let left = t.duration_since(now);
            if left < SLEEP_FADE {
                self.sleep_fading = true;
                let volume = self.settings.volume * sleep_fade_gain(left);
                self.platform.player().set_volume(volume);
            }
        }
        if self.sleep_at.is_some_and(|t| now >= t) {
            self.sleep_at = None;
            g.set_sleep(0);
            g.set_sleep_left("".into());
            self.platform.player().pause();
            self.restore_volume();
        }
        if self.toast_until.is_some_and(|t| now >= t) {
            self.toast_until = None;
            g.set_toast("".into());
        }
        if now.duration_since(self.last_volume_check) > Duration::from_secs(3) {
            self.last_volume_check = now;
            let volumes = self.platform.volumes_signature();
            if volumes != self.last_volumes && !g.get_scanning() {
                let added = volumes.len() > self.last_volumes.len();
                self.last_volumes = volumes;
                self.toast(if added { "Memoria USB conectada" } else { "Memoria USB desconectada" });
                self.scan();
            }
        }
        if state.playing && now.duration_since(self.last_save) > Duration::from_secs(10) {
            self.save_session();
        }
        if self.settings.auto_update && now.duration_since(self.last_update_check) > Duration::from_secs(6 * 3600) {
            self.check_update(false);
        }

        if !visible {
            return Duration::from_millis(400);
        }

        // Solo se tocan propiedades si cambian: así no se redibuja en vano.
        g.set_playing(state.playing);
        g.set_shuffle(state.shuffle);
        g.set_repeat(match state.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        });
        g.set_progress(if state.duration > 0.0 { (state.position / state.duration) as f32 } else { 0.0 });
        g.set_elapsed(library::format_time(state.position).into());
        g.set_total(library::format_time(state.duration).into());
        g.set_remaining(format!("-{}", library::format_time((state.duration - state.position).max(0.0))).into());

        let ms = (state.position * 1000.0) as i64 + 150;
        let line = self.timeline.partition_point(|x| x.1.ms <= ms).checked_sub(1);
        g.set_line(line.map(|i| i as i32).unwrap_or(-1));
        if self.settings.karaoke {
            if let Some(i) = line {
                let start = self.timeline[i].1.ms;
                let end = self.timeline.get(i + 1).map(|x| x.1.ms).unwrap_or(start + 4000);
                g.set_line_progress(((ms - start) as f32 / (end - start).max(1) as f32).clamp(0.0, 1.0));
            }
        }

        let open = g.get_open();
        if open && self.queue_dirty {
            self.refresh_queue();
        }
        if open && self.settings.animations {
            for (i, v) in self.platform.player().levels().into_iter().enumerate() {
                if (self.levels.row_data(i).unwrap_or(0.0) - v).abs() > 0.02 {
                    self.levels.set_row_data(i, v);
                }
            }
        }

        Duration::from_millis(match (state.playing, open) {
            (true, true) => 50,
            (true, false) => 200,
            _ => 250,
        })
    }
}

impl Controller {
    pub fn new(window: &AppWindow, platform: Platform, data: PathBuf) -> Self {
        let mut settings: Settings = settings::load::<Settings>(&data.join("ajustes.json")).sanitized();
        if !data.join("ajustes.json").exists() {
            settings.folders = Platform::default_folders();
        }
        let session: Session = settings::load(&data.join("sesion.json"));
        let (tx, rx) = channel();
        let levels = Rc::new(VecModel::from(vec![0.0f32; crate::player::BARS]));
        let g = window.global::<ui::App>();
        g.set_levels(levels.clone().into());
        g.set_version(updater::CURRENT.into());
        g.set_android(cfg!(target_os = "android"));

        let now = Instant::now();
        let long_ago = now.checked_sub(Duration::from_secs(7 * 3600)).unwrap_or(now);
        let mut app = App {
            window: window.as_weak(),
            platform,
            favorites: session.favorites.iter().cloned().collect(),
            cache: std::sync::Arc::new(lyrics::Cache::new(&data)),
            session,
            settings,
            data,
            tracks: Vec::new(),
            haystacks: Vec::new(),
            by_id: HashMap::new(),
            shown: Vec::new(),
            query: String::new(),
            group: String::new(),
            tx,
            rx,
            current: None,
            was_playing: false,
            queue_dirty: true,
            lyrics: None,
            timeline: Vec::new(),
            levels,
            backdrop_b: false,
            accent: (124, 108, 255),
            ticks: now,
            last_volumes: String::new(),
            last_volume_check: now,
            last_save: now,
            speed_at: 0,
            rec: None,
            ab: AbLoop::default(),
            listened: 0.0,
            listen_mark: None,
            last_update_check: now,
            toast_until: None,
            sleep_at: None,
            sleep_fading: false,
            update: None,
            update_file: None,
            busy_updating: false,
            restored: false,
            cover_for: None,
            import: Import { cancel: Arc::new(AtomicBool::new(false)), busy: false, pending: None },
            ds: None,
            ds_queue: Vec::new(),
            remote: None,
            remote_sig: String::new(),
            quit: false,
        };
        app.last_volumes = app.platform.volumes_signature();
        let (volume, eq) = (app.settings.volume, app.settings.eq);
        app.platform.player().set_volume(volume);
        app.platform.player().set_eq(eq);
        let skip = app.settings.skip_silence;
        app.platform.player().set_skip_silence(skip);
        app.apply_settings();
        g.set_import_tools(if importer::Tools::platform().is_none() { 3 } else if app.import_tools().ready() { 2 } else { 0 });
        g.set_import_progress(-1.0);
        let cached: Vec<Track> = settings::load(&app.path("biblioteca.json"));
        if !cached.is_empty() {
            app.set_library(cached.into_iter().filter(|t| t.source == "local").collect());
        }
        app.refresh_list();
        let data_for_prune = app.data.clone();
        std::thread::spawn(move || cover::prune(&data_for_prune));
        app.scan();
        if app.settings.auto_update {
            app.check_update(false);
        } else {
            app.last_update_check = long_ago;
        }

        let inner = Rc::new(RefCell::new(app));
        Self::connect(window, &inner);
        Controller { inner, timer: Rc::new(slint::Timer::default()) }
    }

    fn connect(window: &AppWindow, inner: &Rc<RefCell<App>>) {
        let g = window.global::<ui::App>();
        macro_rules! on {
            ($method:ident, |$app:ident $(, $arg:ident : $ty:ty)*| $body:block) => {{
                let inner = inner.clone();
                g.$method(move |$($arg: $ty),*| {
                    let mut guard = inner.borrow_mut();
                    let $app: &mut App = &mut guard;
                    $body
                });
            }};
        }

        on!(on_select_view, |a, view: i32| {
            a.group.clear();
            a.query.clear();
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_view(view);
            }
            a.refresh_list();
        });
        on!(on_create_playlist, |a, name: SharedString| {
            if a.create_playlist(&name).is_some() {
                a.playlists_changed();
            }
        });
        on!(on_delete_playlist, |a| {
            let group = a.group.clone();
            a.session.playlists.retain(|p| p.name != group);
            a.group.clear();
            a.playlists_changed();
        });
        on!(on_export_playlist, |a| {
            #[cfg(not(target_os = "android"))]
            a.export_playlist();
        });
        on!(on_import_m3u, |a| {
            #[cfg(not(target_os = "android"))]
            a.import_m3u();
        });
        on!(on_save_queue, |a| {
            let (ids, _) = a.platform.player().queue();
            let keys: Vec<String> = ids.iter().filter_map(|id| a.track(id).map(Track::key)).collect();
            if keys.is_empty() {
                return;
            }
            let mut n = 1;
            let name = loop {
                let name = if n == 1 { "Cola guardada".to_string() } else { format!("Cola guardada {n}") };
                if !a.session.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
                    break name;
                }
                n += 1;
            };
            let count = keys.len();
            a.session.playlists.push(settings::Playlist { name: name.clone(), keys });
            a.playlists_changed();
            a.toast(&format!("Guardada en «{name}» ({})", count_text(count)));
        });
        on!(on_rename_playlist, |a, name: SharedString| {
            let name: String = name.trim().chars().take(60).collect();
            let group = a.group.clone();
            if name.is_empty() || name == group {
                return;
            }
            if a.session.playlists.iter().any(|p| p.name != group && p.name.eq_ignore_ascii_case(&name)) {
                a.toast("Ya hay una playlist con ese nombre");
                return;
            }
            if let Some(list) = a.session.playlists.iter_mut().find(|p| p.name == group) {
                list.name = name.clone();
                a.group = name;
                a.playlists_changed();
            }
        });
        on!(on_playlist_remove, |a, row: i32| {
            let Some(key) = a.shown.get(row as usize).map(|&i| a.tracks[i].key()) else { return };
            let group = a.group.clone();
            if let Some(list) = a.session.playlists.iter_mut().find(|p| p.name == group) {
                if let Some(pos) = list.keys.iter().position(|k| *k == key) {
                    list.keys.remove(pos);
                }
            }
            a.playlists_changed();
        });
        on!(on_add_to_playlist, |a, id: SharedString, index: i32| {
            a.add_to_playlist(&id, index.max(0) as usize);
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_picker_id("".into());
            }
        });
        on!(on_create_and_add, |a, id: SharedString, name: SharedString| {
            if let Some(i) = a.create_playlist(&name) {
                a.add_to_playlist(&id, i);
                if let Some(w) = a.window.upgrade() {
                    w.global::<ui::App>().set_picker_id("".into());
                }
            }
        });
        on!(on_search, |a, text: SharedString| {
            a.query = text.to_string();
            a.refresh_list();
        });
        on!(on_open_group, |a, name: SharedString| {
            a.group = name.to_string();
            a.query.clear();
            a.refresh_list();
        });
        on!(on_go_to_artist, |a| {
            let Some(artist) = a.current.as_deref().and_then(|id| a.track(id)).map(|t| t.artist.clone()) else { return };
            if artist.is_empty() {
                return;
            }
            a.query.clear();
            a.group = artist;
            if let Some(w) = a.window.upgrade() {
                let g = w.global::<ui::App>();
                g.set_view(3);
                g.set_open(false);
            }
            a.refresh_list();
        });
        on!(on_close_group, |a| {
            a.group.clear();
            a.refresh_list();
        });
        on!(on_play_at, |a, row: i32| {
            let list = a.shown.clone();
            if (row as usize) < list.len() {
                a.play_list(list, row as usize);
                if let Some(w) = a.window.upgrade() {
                    w.global::<ui::App>().set_open(true);
                }
            }
        });
        on!(on_cycle_sort, |a| {
            a.settings.sort_mode = (a.settings.sort_mode + 1) % 5;
            a.refresh_list();
            a.save_settings();
        });
        on!(on_shuffle_all, |a| {
            if !a.shown.is_empty() {
                let list = a.shown.clone();
                let start = std::time::UNIX_EPOCH.elapsed().map(|d| d.subsec_nanos() as usize).unwrap_or(0) % list.len();
                a.platform.player().set_shuffle(true);
                a.play_list(list, start);
            }
        });
        on!(on_favorite, |a, id: SharedString| {
            let id = if id.is_empty() { a.current.clone().unwrap_or_default() } else { id.to_string() };
            if let Some(key) = a.track(&id).map(Track::key) {
                if !a.favorites.remove(&key) {
                    a.favorites.insert(key);
                }
                if let (Some(w), Some(t)) = (a.window.upgrade(), a.current.as_deref().and_then(|c| a.track(c))) {
                    w.global::<ui::App>().set_is_favorite(a.favorites.contains(&t.key()));
                }
                a.save_session();
                a.mark_rows();
            }
        });
        on!(on_play_next, |a, id: SharedString| {
            if let Some(t) = a.track(&id).cloned() {
                a.platform.player().play_next(&t);
                a.queue_dirty = true;
                a.toast("Sonará a continuación");
            }
        });
        on!(on_enqueue, |a, id: SharedString| {
            if let Some(t) = a.track(&id).cloned() {
                a.platform.player().enqueue(&t);
                a.queue_dirty = true;
                a.toast("Añadida a la cola");
            }
        });
        on!(on_toggle, |a| { a.platform.player().toggle(); });
        on!(on_next, |a| { a.platform.player().next(); });
        on!(on_prev, |a| { a.platform.player().prev(); });
        on!(on_seek, |a, f: f32| {
            let d = a.duration();
            a.platform.player().seek(f as f64 * d);
        });
        on!(on_nudge, |a, secs: i32| {
            let end = a.duration();
            let to = (a.platform.player().state().position + secs as f64).max(0.0);
            a.platform.player().seek(if end > 0.0 { to.min(end) } else { to });
        });
        on!(on_ab_toggle, |a| {
            let position = a.platform.player().state().position;
            a.ab.press(position);
            let label = a.ab.label();
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_ab_label(label.into());
            }
        });
        on!(on_cycle_speed, |a| {
            a.speed_at = (a.speed_at + 1) % SPEEDS.len();
            let (speed, label) = SPEEDS[a.speed_at];
            a.platform.player().set_speed(speed);
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_speed_label(label.into());
            }
        });
        on!(on_set_volume, |a, v: f32| {
            a.settings.volume = v;
            a.platform.player().set_volume(v);
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_volume(v);
            }
        });
        on!(on_toggle_shuffle, |a| {
            let on = !a.platform.player().state().shuffle;
            a.platform.player().set_shuffle(on);
            a.queue_dirty = true;
        });
        on!(on_cycle_repeat, |a| { a.platform.player().cycle_repeat(); });
        on!(on_jump, |a, i: i32| {
            a.platform.player().jump(i as usize);
            a.queue_dirty = true;
        });
        on!(on_queue_remove, |a, i: i32| {
            a.platform.player().remove_at(i as usize);
            a.queue_dirty = true;
        });
        on!(on_queue_clear, |a| {
            // Se queda solo la canción que suena; de atrás hacia delante para que los números no se muevan.
            let (items, pos) = a.platform.player().queue();
            for i in (0..items.len()).rev().filter(|&i| i != pos) {
                a.platform.player().remove_at(i);
            }
            a.queue_dirty = true;
            a.toast("Cola vaciada");
        });
        on!(on_lyric_tap, |a, i: i32| {
            let Some(&(original, ref line)) = a.timeline.get(i as usize) else { return };
            let at = line.ms;
            let syncing = a.window.upgrade().is_some_and(|w| w.global::<ui::App>().get_syncing());
            if !syncing {
                a.platform.player().seek(at as f64 / 1000.0);
                return;
            }
            // "Esta línea está sonando ahora": se fija como punto de referencia.
            let now = (a.platform.player().state().position * 1000.0) as i64 - 250;
            if let Some(l) = &mut a.lyrics {
                l.anchors.retain(|x| x.0 < original);
                l.anchors.push((original, now));
                a.save_lyrics();
                a.show_lyrics();
            }
        });
        on!(on_paste_lyrics, |a, text: SharedString| {
            // Si lo pegado ya trae tiempos ([mm:ss.xx]), se usa como letra sincronizada.
            let timed = lrc::parse(&text);
            let timed = if timed.len() >= 4 { timed } else { Vec::new() };
            let lines: Vec<&str> = if timed.is_empty() {
                // Los títulos de sección («[Verso 1]», «[Coro]») no se cantan: fuera.
                text.lines().map(str::trim).filter(|l| !l.is_empty() && !(l.starts_with('[') && l.ends_with(']'))).collect()
            } else {
                timed.iter().map(|l| l.text.as_str()).collect()
            };
            if lines.len() < 2 {
                a.toast("Pega la letra entera (varias líneas)");
                return;
            }
            let Some(t) = a.current.as_deref().and_then(|i| a.track(i)).cloned() else { return };
            let l = a.lyrics.get_or_insert_with(Lyrics::default);
            l.versions.push(lyrics::Version {
                title: t.title.clone(),
                artist: t.artist.clone(),
                source: "Pegada por ti".into(),
                duration: t.duration,
                length: matching::Length::Exact,
                score: 1.0,
                plain: lines.join("\n"),
                synced: timed.clone(),
                instrumental: false,
            });
            l.chosen = l.versions.len() - 1;
            l.offset_ms = 0;
            l.anchors.clear();
            l.auto_aligned = false;
            l.keep_order();
            a.save_lyrics();
            a.show_lyrics();
            a.toast(if timed.is_empty() { "Letra guardada. Pulsa «Sincronizar letra» para ponerle tiempos" } else { "Letra sincronizada guardada" });
        });
        on!(on_rec_start, |a| {
            let Some(v) = a.lyrics.as_ref().and_then(|l| l.current()) else { return };
            let lines: Vec<String> = v.plain.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            if lines.is_empty() {
                return;
            }
            a.rec = Some(Recording { lines, stamps: Vec::new() });
            // Se empieza desde el principio de la canción.
            a.platform.player().seek(0.0);
            a.platform.player().play();
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_recording(true);
            }
            a.show_recording();
        });
        on!(on_rec_mark, |a| {
            let position = (a.platform.player().state().position * 1000.0) as i64;
            let Some(r) = &mut a.rec else { return };
            if r.mark(position) {
                a.finish_recording();
            } else {
                a.show_recording();
            }
        });
        on!(on_rec_undo, |a| {
            let Some(r) = &mut a.rec else { return };
            r.stamps.pop();
            // Se vuelve un poco antes de la línea anterior para poder marcarla otra vez.
            let back = r.stamps.last().map_or(0, |&ms| (ms - 1500).max(0));
            a.platform.player().seek(back as f64 / 1000.0);
            a.show_recording();
        });
        on!(on_rec_cancel, |a| {
            a.rec = None;
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_recording(false);
            }
        });
        on!(on_save_lrc, |a| {
            let Some(id) = a.current.clone() else { return };
            let Some(v) = a.lyrics.as_ref().and_then(|l| l.current()).filter(|v| !v.synced.is_empty()) else { return };
            let text = lyrics::publish::build_lrc(&v.synced);
            match Platform::save_sidecar(&id, &text) {
                Ok(()) => a.toast("Letra guardada en un .lrc junto a la canción"),
                Err(e) => a.toast(&e),
            }
        });
        on!(on_upload_lyrics, |a| {
            let Some(t) = a.current.as_deref().and_then(|i| a.track(i)).cloned() else { return };
            let Some(v) = a.lyrics.as_ref().and_then(|l| l.current()).filter(|v| v.source == OWN_SOURCE && !v.synced.is_empty()) else { return };
            let (synced, plain) = (lyrics::publish::build_lrc(&v.synced), v.plain.clone());
            a.toast("Subiendo la letra a LRCLIB…");
            let tx = a.tx.clone();
            std::thread::spawn(move || {
                let song = lyrics::publish::Song { title: &t.title, artist: &t.artist, album: &t.album, duration: t.duration, plain: &plain, synced: &synced };
                let _ = tx.send(Msg::Published(lyrics::publish::publish("https://lrclib.net", &song)));
            });
        });
        on!(on_offset, |a, delta: i32| {
            if let Some(l) = &mut a.lyrics {
                if l.anchors.is_empty() {
                    l.offset_ms += delta as i64;
                } else {
                    l.anchors.iter_mut().for_each(|x| x.1 += delta as i64);
                }
                a.save_lyrics();
                a.show_lyrics();
            }
        });
        on!(on_reset_sync, |a| {
            if let Some(l) = &mut a.lyrics {
                l.offset_ms = 0;
                l.anchors.clear();
                l.auto_aligned = false;
                a.save_lyrics();
                a.show_lyrics();
            }
        });
        on!(on_choose_version, |a, i: i32| {
            if let Some(l) = &mut a.lyrics {
                l.chosen = (i as usize).min(l.versions.len().saturating_sub(1));
                l.offset_ms = 0;
                l.anchors.clear();
                l.auto_aligned = false;
                a.save_lyrics();
                a.show_lyrics();
                a.maybe_align();
            }
        });
        on!(on_find_lyrics, |a, text: SharedString| {
            if let Some(t) = a.current.as_deref().and_then(|i| a.track(i)).cloned() {
                if !text.trim().is_empty() {
                    a.find_lyrics(&t, Some(text.trim().to_string()), false);
                }
            }
        });
        on!(on_recognize, |a| {
            if let Some(t) = a.current.as_deref().and_then(|i| a.track(i)).cloned() {
                a.find_lyrics(&t, None, true);
            }
        });
        on!(on_import_start, |a, url: SharedString| { a.start_import(&url); });
        on!(on_ds_changed, |a| {
            if let Some(w) = a.window.upgrade() {
                let g = w.global::<ui::App>();
                if a.ds.is_none() {
                    a.settings.ds_netlify_url = g.get_ds_netlify_url().trim().to_string();
                    a.settings.ds_api_key = g.get_ds_api_key().trim().to_string();
                    a.settings.ds_bridge_secret = g.get_ds_bridge_secret().trim().to_string();
                    a.settings.ds_register_key = g.get_ds_register_key().trim().to_string();
                    a.settings.import_cookies = g.get_import_cookies().trim().trim_matches('"').to_string();
                    a.save_settings();
                }
            }
        });
        on!(on_ds_start, |a| {
            // Lo escrito en las cajas se guarda al pulsar START, aunque no se haya dado a Intro.
            if let Some(w) = a.window.upgrade() {
                let g = w.global::<ui::App>();
                a.settings.ds_netlify_url = g.get_ds_netlify_url().trim().to_string();
                a.settings.ds_api_key = g.get_ds_api_key().trim().to_string();
                a.settings.ds_bridge_secret = g.get_ds_bridge_secret().trim().to_string();
                a.settings.ds_register_key = g.get_ds_register_key().trim().to_string();
                a.settings.import_cookies = g.get_import_cookies().trim().trim_matches('"').to_string();
                a.save_settings();
            }
            a.ds_start();
        });
        on!(on_ds_stop, |a| {
            if let Some(h) = &a.ds {
                h.stop();
            }
        });
        on!(on_ds_search, |a, q: SharedString| { a.ds_search(&q); });
        on!(on_ds_download, |a, url: SharedString| { a.ds_submit_url(&url); });
        on!(on_ds_check, |a| {
            if let Some(r) = a.ds_remote() {
                r.check();
            }
        });
        on!(on_ds_submit, |a, url: SharedString| { a.ds_submit_url(&url); });
        on!(on_ds_cancel, |a, id: SharedString| {
            match (&a.ds, &a.remote) {
                (Some(h), _) if !h.finished() => h.cancel(&id),
                (_, Some(r)) => r.cancel(&id),
                _ => {}
            }
        });
        on!(on_import_cancel, |a| { a.import.cancel.store(true, Ordering::Relaxed); });
        on!(on_import_install, |a| {
            let Some(w) = a.window.upgrade() else { return };
            let g = w.global::<ui::App>();
            if g.get_import_tools() == 1 {
                return;
            }
            g.set_import_tools(1);
            a.set_import_status("Descargando herramientas… 0 %", 0.0);
            let (tx, data) = (a.tx.clone(), a.data.clone());
            std::thread::spawn(move || {
                let progress = tx.clone();
                let r = importer::Tools::new(&data).install(&mut |p| {
                    let _ = progress.send(Msg::ImportInstall(p));
                });
                let _ = tx.send(Msg::ImportTools(r));
            });
        });
        on!(on_import_remove_tools, |a| {
            if a.import.busy {
                return;
            }
            a.import_tools().remove();
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_import_tools(0);
            }
            a.set_import_status("Herramientas borradas.", -1.0);
        });
        on!(on_add_folder, |a| { a.platform.pick_folder(); });
        on!(on_remove_folder, |a, i: i32| {
            if (i as usize) < a.settings.folders.len() {
                let folder = a.settings.folders.remove(i as usize);
                a.platform.forget_folder(&folder);
                a.save_settings();
                a.apply_settings();
                a.scan();
            }
        });
        on!(on_settings_changed, |a| {
            if let Some(w) = a.window.upgrade() {
                let g = w.global::<ui::App>();
                a.settings.online_lyrics = g.get_online_lyrics();
                a.settings.online_covers = g.get_online_covers();
                a.settings.netease = g.get_netease();
                a.settings.lyrica_url = g.get_lyrica_url().to_string();
                a.settings.acoustid_key = g.get_acoustid_key().trim().to_string();
                a.settings.import_cookies = g.get_import_cookies().trim().trim_matches('"').to_string();
                a.settings.karaoke = g.get_karaoke();
                a.settings.lyric_size = g.get_lyric_size().clamp(0, 2) as u8;
                if a.settings.skip_silence != g.get_skip_silence() {
                    a.settings.skip_silence = g.get_skip_silence();
                    let on = a.settings.skip_silence;
                    a.platform.player().set_skip_silence(on);
                }
                a.settings.gpu = g.get_gpu();
                a.settings.animations = g.get_animations();
                a.settings.close_to_tray = g.get_close_to_tray();
                a.settings.auto_update = g.get_auto_update();
                let channel = a.settings.devbuilds != g.get_devbuilds();
                a.settings.devbuilds = g.get_devbuilds();
                a.settings.accent_from_cover = g.get_accent_from_cover();
                a.save_settings();
                a.apply_settings();
                if channel {
                    a.check_update(true);
                }
            }
        });
        on!(on_clear_lyrics, |a| {
            a.cache.clear();
            a.toast("Letras borradas");
        });
        on!(on_set_eq, |a, band: i32, gain: f32| {
            if let Some(slot) = a.settings.eq.get_mut(band as usize) {
                *slot = gain.round();
                let eq = a.settings.eq;
                a.platform.player().set_eq(eq);
                if let Some(w) = a.window.upgrade() {
                    w.global::<ui::App>().get_eq().set_row_data(band as usize, gain.round());
                }
            }
        });
        on!(on_set_sleep, |a, minutes: i32| {
            a.restore_volume();
            let native = a.platform.set_sleep(minutes);
            a.sleep_at = (!native && minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes as u64 * 60));
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_sleep(minutes);
            }
        });
        on!(on_check_update, |a| { a.check_update(true); });
        on!(on_install_update, |a| { a.install_update(); });
        on!(on_skip_update, |a| {
            if let Some(u) = &a.update {
                a.settings.skipped_version = u.version.clone();
                a.save_settings();
            }
            if let Some(w) = a.window.upgrade() {
                w.global::<ui::App>().set_update_state(0);
            }
        });
        on!(on_close_overlay, |a| { a.back(); });
    }

    /// Arranca el latido; ajusta solo su frecuencia.
    pub fn start(&self) {
        fn schedule(inner: Rc<RefCell<App>>, timer: Rc<slint::Timer>, delay: Duration) {
            let (i, t) = (inner.clone(), timer.clone());
            timer.start(slint::TimerMode::SingleShot, delay, move || {
                let next = {
                    let mut app = i.borrow_mut();
                    let next = app.tick();
                    if app.quit {
                        let _ = slint::quit_event_loop();
                    }
                    next
                };
                schedule(i.clone(), t.clone(), next);
            });
        }
        schedule(self.inner.clone(), self.timer.clone(), Duration::from_millis(30));
    }

    /// Lo que se envíe desde la bandeja del sistema.
    pub fn event(&self, e: Event) {
        self.inner.borrow_mut().event(e);
    }

    /// Suelta lo que solo hace falta con la ventana abierta (carátulas grandes, listas dibujadas).
    pub fn release_memory(&self) {
        crate::platform::trim_memory();
    }

    pub fn close_to_tray(&self) -> bool {
        let a = self.inner.borrow();
        a.settings.close_to_tray && a.current.is_some()
    }

    pub fn shutdown(&self) {
        let mut a = self.inner.borrow_mut();
        // Cerrar la app apaga el servidor de descargas de forma ordenada: no queda ningún proceso.
        a.ds = None;
        a.remote = None;
        a.save_session();
        a.save_settings();
        // Versión estable ya descargada: se instala al salir, sin molestar.
        #[cfg(not(target_os = "android"))]
        if !a.quit && a.settings.auto_update && a.update.as_ref().is_some_and(|u| !u.devbuild) {
            if let Some(file) = a.update_file.clone() {
                let _ = a.platform.install(&file, false);
            }
        }
    }
}

/// Android: pasa las canciones bajadas de la carpeta privada a la música del teléfono (MediaStore) y borra la copia.
/// Devuelve solo los nombres de archivo, que es lo que luego se busca en la biblioteca.
#[cfg(target_os = "android")]
fn store_downloads(imp: importer::Imported) -> Result<importer::Imported, String> {
    let mut saved = Vec::new();
    let mut last_error = String::new();
    for f in &imp.files {
        let Some(name) = f.file_name().and_then(|n| n.to_str()) else { continue };
        let answer = crate::platform::call("saveAudio", &format!("{}\n{}", f.display(), name));
        if answer == "ok" {
            saved.push(PathBuf::from(name));
        } else {
            last_error = answer;
        }
        let _ = std::fs::remove_file(f);
    }
    if saved.is_empty() {
        return Err(format!("No se pudo guardar en la música del teléfono. {last_error}").trim().to_string());
    }
    Ok(importer::Imported { name: imp.name, total: imp.total, files: saved })
}

#[cfg(test)]
mod recording_tests {
    use super::Recording;

    #[test]
    fn los_tiempos_marcados_solo_crecen_y_la_ultima_termina() {
        let mut r = Recording { lines: vec!["a".into(), "b".into(), "c".into()], stamps: vec![] };
        assert!(!r.mark(100)); // se adelanta, y no baja de 0
        assert!(!r.mark(1_000));
        assert!(r.mark(1_000));
        assert_eq!(r.stamps, vec![0, 800, 810]);
    }
}

#[cfg(test)]
mod sleep_fade_tests {
    use super::*;

    #[test]
    fn el_volumen_baja_de_forma_lineal_hasta_cero() {
        assert_eq!(sleep_fade_gain(Duration::from_secs(60)), 1.0);
        assert_eq!(sleep_fade_gain(SLEEP_FADE), 1.0);
        assert!((sleep_fade_gain(SLEEP_FADE / 2) - 0.5).abs() < 1e-6);
        assert_eq!(sleep_fade_gain(Duration::ZERO), 0.0);
    }

    #[test]
    fn el_tiempo_que_queda_se_lee_en_segundos_o_minutos() {
        assert_eq!(sleep_left_text(Duration::from_millis(300)), "Se pausará en 1 s");
        assert_eq!(sleep_left_text(Duration::from_secs(45)), "Se pausará en 45 s");
        assert_eq!(sleep_left_text(Duration::from_secs(60)), "Se pausará en 1 min");
        assert_eq!(sleep_left_text(Duration::from_secs(61)), "Se pausará en 2 min");
        assert_eq!(sleep_left_text(Duration::from_secs(30 * 60)), "Se pausará en 30 min");
    }
}

#[cfg(test)]
mod stats_tests {
    use super::*;

    fn track(id: &str, title: &str, secs: f64) -> Track {
        Track { id: id.into(), title: title.into(), artist: "A".into(), duration: secs, source: "local".into(), ..Default::default() }
    }

    #[test]
    fn el_resumen_ordena_por_escuchas_y_solo_cuenta_lo_que_hay() {
        let tracks = vec![track("/a", "Uno", 120.0), track("/b", "Dos", 180.0), track("/c", "Tres", 60.0)];
        let mut plays = std::collections::HashMap::new();
        plays.insert(tracks[1].key(), 5);
        plays.insert(tracks[0].key(), 2);
        plays.insert("/borrada".to_string(), 99);
        let text = stats_text(&tracks, &plays, 5);
        assert!(text.starts_with("3 canciones · 6 min"), "{text}");
        assert!(text.contains("2 escuchadas · 7 reproducciones"), "{text}");
        assert!(text.find("1. Dos").unwrap() < text.find("2. Uno").unwrap(), "{text}");
        assert!(!text.contains("Tres"));
        assert!(stats_text(&tracks, &Default::default(), 5).contains("Aún no hay"));
        assert_eq!(stats_text(&[], &plays, 5), "");
    }
}

#[cfg(test)]
mod ab_tests {
    use super::AbLoop;

    #[test]
    fn el_tramo_ab_se_marca_repite_y_se_quita() {
        let mut ab = AbLoop::default();
        assert_eq!(ab.label(), "A–B");
        ab.press(10.0);
        assert_eq!((ab.a, ab.b), (Some(10.0), None));
        assert_eq!(ab.jump_back(50.0), None); // sin B no repite
        ab.press(10.5); // B demasiado cerca: se mueve A
        assert_eq!((ab.a, ab.b), (Some(10.5), None));
        ab.press(30.0);
        assert_eq!(ab.b, Some(30.0));
        assert_eq!(ab.jump_back(29.9), None);
        assert_eq!(ab.jump_back(30.0), Some(10.5));
        assert_eq!(ab.label(), "A 0:10 – B 0:30 ✕");
        ab.press(40.0);
        assert_eq!(ab, AbLoop::default());
    }
}

