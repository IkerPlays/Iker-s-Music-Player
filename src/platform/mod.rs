//! Lo que cambia entre PC y Android, detrás de las mismas funciones.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;

#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::*;

/// Avisos del sistema hacia la app.
pub enum Event {
    /// El usuario eligió una carpeta.
    Folder(String),
    Toggle,
    Play,
    Pause,
    Next,
    Prev,
    Seek(f64),
    Show,
    Quit,
    /// Botón «atrás» de Android.
    Back,
    Rescan,
}
