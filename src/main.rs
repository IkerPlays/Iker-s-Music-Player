#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), slint::PlatformError> {
    use ikers_music::app::Controller;
    use ikers_music::platform::{single_instance, Event, Platform};
    use ikers_music::{ui, AppWindow, Tray};
    use slint::ComponentHandle;
    use std::rc::Rc;

    let Some(instance) = single_instance() else { return Ok(()) };
    let data = Platform::data_dir();
    // Sin consola (Windows), un fallo no deja rastro: se apunta en errores.log para poder revisarlo.
    {
        let log = data.join("errores.log");
        if std::fs::metadata(&log).is_ok_and(|m| m.len() > 200_000) {
            let _ = std::fs::remove_file(&log);
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
                let _ = writeln!(f, "[{}] v{} {info}", std::time::UNIX_EPOCH.elapsed().map(|d| d.as_secs()).unwrap_or(0), ikers_music::updater::CURRENT);
            }
            previous(info);
        }));
    }
    let session = ikers_music::settings::load(&data.join("sesion.json"));
    let settings: ikers_music::settings::Settings = ikers_music::settings::load(&data.join("ajustes.json"));
    // Por software se gasta mucha menos memoria y nada de GPU.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let renderer = if settings.gpu { "femtovg" } else { "software" };
        slint::BackendSelector::new().backend_name("winit".into()).renderer_name(renderer.into()).select()?;
    }
    let window = AppWindow::new()?;
    let controller = Rc::new(Controller::new(&window, Platform::new(&session, instance), data));

    // Icono en la bandeja: la música sigue aunque se cierre la ventana.
    let tray = Tray::new().ok().filter(|t| t.show().is_ok());
    if let Some(tray) = &tray {
        let g = tray.global::<ui::App>();
        let c = controller.clone();
        g.on_toggle(move || c.event(Event::Toggle));
        let c = controller.clone();
        g.on_next(move || c.event(Event::Next));
        let c = controller.clone();
        g.on_prev(move || c.event(Event::Prev));
        let c = controller.clone();
        tray.on_show_window(move || c.event(Event::Show));
        tray.on_quit(|| {
            let _ = slint::quit_event_loop();
        });
    }

    let c = controller.clone();
    let has_tray = tray.is_some();
    window.window().on_close_requested(move || {
        if !(has_tray && c.close_to_tray()) {
            let _ = slint::quit_event_loop();
        } else {
            c.release_memory();
        }
        slint::CloseRequestResponse::HideWindow
    });

    // Escondida en la bandeja, la app devuelve su memoria al sistema.
    let trimmer = slint::Timer::default();
    {
        let weak = window.as_weak();
        let mut ticks = 0u32;
        trimmer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(20), move || {
            ticks += 1;
            // Escondida, cada 20 s; a la vista, cada minuto y medio (un recorte es barato pero no gratis).
            let hidden = weak.upgrade().is_some_and(|w| !w.window().is_visible());
            if hidden || ticks.is_multiple_of(5) {
                ikers_music::platform::trim_memory();
            }
        });
    }

    controller.start();
    window.show()?;
    slint::run_event_loop_until_quit()?;
    controller.shutdown();
    Ok(())
}

#[cfg(target_os = "android")]
fn main() {}
