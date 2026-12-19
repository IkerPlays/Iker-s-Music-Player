slint::include_modules!();

/// Tipos generados por la interfaz.
pub mod ui {
    pub use crate::{App, DsHit, DsJob, GroupRow, Theme, TrackRow};
}

pub mod app;
mod art;
pub mod cover;
pub mod core;
mod decode;
pub mod http;
pub mod download_server;
pub mod importer;
pub mod library;
pub mod lyrics;
pub mod platform;
pub mod player;
pub mod settings;
pub mod updater;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(android: slint::android::AndroidApp) {
    platform::start(android);
}
