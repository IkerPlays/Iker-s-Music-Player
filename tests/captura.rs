//! Capturas de la interfaz con el renderizador por software (para revisar textos cortados sin abrir la app).
//! Solo si IKM_CAPTURAS=carpeta: `IKM_CAPTURAS=/tmp/cap cargo test --test captura` deja archivos .ppm.
use ikers_music::ui::{App, DsHit, DsJob, TrackRow};
use ikers_music::AppWindow;
use slint::{ModelRc, VecModel};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use std::rc::Rc;

struct P(Rc<MinimalSoftwareWindow>, std::time::Instant);
impl Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> std::time::Duration {
        self.1.elapsed()
    }
}

#[test]
fn capturas() {
    let Ok(dir) = std::env::var("IKM_CAPTURAS") else { return };
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win.clone(), std::time::Instant::now()))).unwrap();
    let ui = AppWindow::new().unwrap();
    let app = ui.global::<App>();
    let fila = |t: &str, s: &str, p: bool| TrackRow { id: t.into(), title: t.into(), subtitle: s.into(), time: "3:42".into(), favorite: p, playing: p, usb: false };
    app.set_tracks(ModelRc::new(VecModel::from(vec![
        fila("Una canción con un título larguísimo que no cabe en la fila del móvil", "Un artista con un nombre también muy largo · Álbum de prueba", true),
        fila("Bad Guy", "Billie Eilish · When We All Fall Asleep", false),
        fila("Canción corta", "Yo", false),
    ])));
    app.set_groups(ModelRc::new(VecModel::from(vec![
        ikers_music::ui::GroupRow { name: "Un álbum con un nombre larguísimo que no cabe en una sola línea del móvil".into(), detail: "Un artista con nombre largo · 12 canciones".into() },
        ikers_music::ui::GroupRow { name: "Corto".into(), detail: "1 canción".into() },
    ])));
    app.set_playlist_names(ModelRc::new(VecModel::from(vec!["Mi lista".into()])));
    app.set_count("3 canciones".into());
    app.set_has_track(true);
    app.set_android(std::env::var("IKM_ANDROID").is_ok());
    app.set_title("Una canción con un título larguísimo que no cabe en la fila del móvil".into());
    app.set_artist("Un artista con un nombre también muy largo".into());
    app.set_version("1.3.0-dev.9".into());
    app.set_progress(0.4);
    app.set_playing(true);
    app.set_lines(ModelRc::new(VecModel::from(vec!["Primera línea de la letra".into(), "Segunda línea, bastante más larga que la anterior para ver si se parte bien en el móvil".into(), "Tercera".into()])));
    app.set_line(1);
    if std::env::var("IKM_SINLETRA").is_ok() {
        app.set_lines(ModelRc::default());
        app.set_lyrics_status("No se han encontrado letras para esta canción. Prueba a buscar a mano o activa las letras en Internet en Ajustes.".into());
        app.set_lyrics_searching(false);
        app.set_plain("".into());
    }
    if std::env::var("IKM_GRABAR").is_ok() {
        app.set_lines(ModelRc::default());
        app.set_can_record(true);
        app.set_recording(true);
        app.set_rec_prev("Primera línea de la letra".into());
        app.set_rec_next("Segunda línea, bastante más larga que la anterior para ver si se parte bien en el móvil".into());
        app.set_rec_count("1 de 24".into());
    }
    app.set_ds_phase(2);
    app.set_ds_tunnel("https://un-nombre-muy-largo-de-prueba-aleatorio.trycloudflare.com".into());
    app.set_ds_spotdl("4.6.0".into());
    app.set_ds_yubal("1.0".into());
    app.set_ds_ffmpeg("7.1".into());
    app.set_ds_uptime("1 h 12 min".into());
    app.set_ds_active(1);
    app.set_ds_pending(2);
    app.set_ds_jobs(ModelRc::new(VecModel::from(vec![DsJob { id: "a".into(), name: "Playlist de un amigo con nombre largo larguísimo".into(), status: "running".into(), detail: "Canción 12 de 40 · Bad Guy - Billie Eilish".into(), progress: 0.3, active: true }])));
    app.set_ds_results(ModelRc::new(VecModel::from(vec![DsHit { title: "Título de resultado muy largo para comprobar el recorte".into(), artist: "Artista".into(), detail: "3:14".into(), url: "x".into() }])));
    let largo = "Novedades de la versión: ".to_string() + &"- Un cambio con bastante texto para comprobar que las notas no se salen del cuadro. ".repeat(40);
    app.set_update_notes(largo.into());
    app.set_update_version("1.3.0".into());
    app.set_update_state(0);
    app.set_import_open(false);
    app.set_import_tools(2);
    app.set_import_status("Descargando 3 de 40 · una canción con un título muy largo para ver el recorte".into());
    app.set_import_progress(0.3);
    app.set_import_busy(true);
    app.set_import_log("línea de registro uno\nlínea de registro dos con mucho más texto para ver cómo se corta en pantallas pequeñas".into());
    app.set_queue(ModelRc::new(VecModel::from(vec![fila("Una canción con un título larguísimo que no cabe en la fila del móvil", "Un artista con un nombre también muy largo", true), fila("Bad Guy", "Billie Eilish", false)])));
    app.set_toast("Un aviso bastante largo para ver cómo se muestra en el móvil sin cortarse feo".into());
    app.set_versions(ModelRc::new(VecModel::from(vec!["Versión original · 3:14".into(), "Versión en vivo de otro grupo muy largo · 4:02".into()])));
    if std::env::var("IKM_IMPORT").is_ok() {
        app.set_import_open(true);
        app.set_import_tools(2);
        app.set_import_busy(true);
        app.set_import_status("Descargando 3 de 40 · una canción con un título muy largo para ver el recorte".into());
        app.set_import_progress(0.3);
        app.set_import_log("línea de registro uno\nlínea de registro dos con mucho más texto para ver cómo se corta en pantallas pequeñas".into());
    }
    if std::env::var("IKM_VACIA").is_ok() {
        app.set_tracks(ModelRc::default());
        app.set_count("0 canciones".into());
        app.set_has_track(false);
    }
    for (name, w, h, view, open, tab) in [
        ("movil-cola", 390u32, 800u32, 0, true, 2),
        ("movil-lista", 390, 800, 0, false, 0),
        ("movil-albumes", 390, 800, 2, false, 0),
        ("movil-playlists", 390, 800, 5, false, 0),
        ("pc-albumes", 1100, 720, 2, false, 0),
        ("estrecho-360", 360, 640, 0, true, 0),
        ("estrecho-360-list", 360, 640, 0, false, 0),
        ("estrecho-320-list", 320, 640, 0, false, 0),
        ("movil-ajustes", 390, 3000, 6, false, 0),
        ("movil-reproduciendo", 390, 800, 0, true, 0),
        ("movil-letra", 390, 800, 0, true, 1),
        ("pc-ajustes", 1100, 1500, 6, false, 0),
        ("pc-lista", 1100, 720, 0, false, 0),
    ] {
        app.set_view(view);
        app.set_open(open);
        app.set_tab(tab);
        win.set_size(PhysicalSize::new(w, h));
        ui.show().unwrap();
        for _ in 0..6 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            slint::platform::update_timers_and_animations();
        }
        let mut buf = vec![Rgb8Pixel::default(); (w * h) as usize];
        win.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        let raw: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        image_save(&format!("{dir}/{name}.ppm"), w, h, &raw);
    }
}

fn image_save(path: &str, w: u32, h: u32, rgb: &[u8]) {
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.extend_from_slice(rgb);
    std::fs::write(path, out).unwrap();
}
