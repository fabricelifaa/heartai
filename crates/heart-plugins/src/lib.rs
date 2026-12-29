//! Plugins d'émotion : lecture, vérification et isolation WebAssembly.

mod loader;
mod wasm;

pub use loader::{PluginHost, builtin_plugins, is_intact, parse_manifest, read_folder};

/// Plugin illisible ou contraire aux règles.
#[derive(Debug, thiserror::Error)]
#[error("plugin refusé : {0}")]
pub struct PluginError(pub String);
