//! Plugins d'émotion et moteur qui relie le calcul au stockage.

mod engine;
mod error;
mod loader;
mod wasm;

pub use engine::{
    Applied, DecideRequest, Engine, Export, FeelRequest, FeelResult, ReplayReport, now_ms,
};
pub use error::EngineError;
pub use loader::{builtin_plugins, parse_manifest, read_folder};
