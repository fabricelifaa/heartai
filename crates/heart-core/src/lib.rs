//! Calcul pur du cœur simulé : émotions, oubli et décision.
//!
//! Cette bibliothèque n'accède ni au réseau, ni au disque, ni à l'horloge :
//! l'heure et l'état lui sont passés en paramètres.

mod chance;
mod decision;
mod emotion;
mod engine;
mod impulse;
mod memory;
mod scores;

pub use chance::Seed;
pub use decision::{Candidate, Decision, OptionScore, Stakes, decide};
pub use emotion::{
    Baseline, Context, DeltaRule, Emotion, EmotionDef, EmotionKind, Expression, Gain, ImpulseRule,
    Registry,
};
pub use engine::{
    Change, EmotionState, EmotionView, FeelOutcome, Moment, Mood, States, Warning, base, decay,
    feel, mood,
};
pub use impulse::{Impulse, impulse};
pub use memory::{MEMORY_THRESHOLD, iso_date, recall_score};
pub use scores::{Appraisal, AppraisalKey, FeatureKey, Features, Personality, Profile, Trait};

/// Donnée refusée, avec la raison.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub String);

/// Écrit des octets en hexadécimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Refuse une valeur hors limites ou non finie, sans jamais la corriger.
fn check_range(name: &str, value: f64, min: f64, max: f64) -> Result<(), Invalid> {
    // `contains` est faux pour NaN.
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(Invalid(format!(
            "{name} doit être compris entre {min} et {max} (reçu : {value})"
        )))
    }
}
