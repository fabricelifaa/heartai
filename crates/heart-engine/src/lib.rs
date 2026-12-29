//! Point d'entrée unique du cœur simulé. Le serveur MCP, l'API HTTP et la
//! ligne de commande passent par lui, et un programme Rust peut l'utiliser
//! directement, sans modèle d'IA :
//!
//! ```
//! use heart_engine::{Catalog, Engine, FeelRequest, Personality, now_ms};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let folder = tempfile::tempdir()?;
//! # let path = folder.path().join("heart.db");
//! let mut engine = Engine::open(&path, now_ms())?;
//! engine.create_heart("rex", "Rex", &Personality::NEUTRAL.into(), now_ms())?;
//! let event = FeelRequest {
//!     summary: "Rex découvre une grotte".into(),
//!     appraisal: Catalog::builtin()?.event("discovery")?,
//!     remember: false,
//! };
//! let result = engine.feel("rex", "tour-1", &event, now_ms())?;
//! assert!(result.emotions["curiosity"].after > result.emotions["curiosity"].before);
//! # Ok(())
//! # }
//! ```

mod catalog;
mod engine;
mod error;
mod loader;

pub use catalog::Catalog;
pub use engine::{
    Applied, DecideRequest, Engine, Export, FeelRequest, FeelResult, MemoryView, RecallResult,
    ReplayReport, now_ms,
};
pub use error::EngineError;
pub use heart_core::{
    Appraisal, Candidate, Change, Decision, Features, Impulse, Invalid, Mood, OptionScore,
    Personality, Profile, Stakes, Warning, hex, iso_date,
};
pub use heart_plugins::{PluginError, read_folder};
pub use heart_store::{Heart, Memory, PluginInfo, PluginRecord, SqliteStore, Store, StoreError};
