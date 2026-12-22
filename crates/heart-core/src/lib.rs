//! Calcul pur du cœur simulé : émotions, oubli et décision.
//!
//! Cette bibliothèque n'accède ni au réseau, ni au disque, ni à l'horloge :
//! l'heure et l'état lui sont passés en paramètres.

mod decision;
mod emotion;
mod engine;
mod memory;
mod scores;

pub use decision::{Candidate, Decision, OptionScore, decide};
pub use emotion::{
    Baseline, Context, DeltaRule, Emotion, EmotionDef, EmotionKind, Expression, Gain, Registry,
};
pub use engine::{
    Change, EmotionState, EmotionView, FeelOutcome, Mood, States, Warning, base, decay, feel, mood,
};
pub use memory::{MEMORY_THRESHOLD, iso_date, recall_score};
pub use scores::{Appraisal, AppraisalKey, FeatureKey, Features, Personality, Trait};

/// Donnée refusée, avec la raison.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Invalid(pub String);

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
