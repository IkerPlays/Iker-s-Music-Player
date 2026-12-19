//! Servidor de descargas (solo PC): arranca y para, a mano, el puente local que corre spotDL, Yubal y FFmpeg
//! en este ordenador, y habla con la API pública de Netlify para crear y seguir las descargas.
//!
//! Regla de oro: con el servidor APAGADO no hay ningún proceso, ningún hilo y ninguna conexión de este módulo.
//! Nada se reconecta solo: cada arranque lo pide la persona con START.

pub mod api_client;
pub mod controller;
pub mod models;
pub mod process_manager;
pub mod remote;
pub mod state;

pub use api_client::SearchHit;
pub use controller::{Config, Event, Handle};
pub use remote::{Remote, RemoteConfig};
pub use models::{JobView, LocalStatus};
pub use state::Phase;
