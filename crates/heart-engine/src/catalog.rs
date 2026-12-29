//! Catalogue : traduit un mot en notes, pour se passer d'un modèle d'IA.

use std::collections::BTreeMap;

use heart_core::{Appraisal, Features, Invalid};
use serde::Deserialize;

const DEFAULT: &str = include_str!("../../../catalog/default.toml");

/// Mots connus d'une application. Le journal garde les notes, pas le mot :
/// modifier un catalogue ne change pas le passé.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    events: BTreeMap<String, Appraisal>,
    #[serde(default)]
    actions: BTreeMap<String, Features>,
}

impl Catalog {
    /// Lit et vérifie un catalogue au format TOML.
    pub fn parse(source: &str) -> Result<Self, Invalid> {
        let catalog: Self = toml::from_str(source).map_err(|error| Invalid(error.to_string()))?;
        for (word, appraisal) in &catalog.events {
            check(word, appraisal.validate())?;
        }
        for (word, features) in &catalog.actions {
            check(word, features.validate())?;
        }
        Ok(catalog)
    }

    /// Catalogue livré avec le moteur.
    pub fn builtin() -> Result<Self, Invalid> {
        Self::parse(DEFAULT)
    }

    /// Notes d'un événement, par exemple `discovery`.
    pub fn event(&self, word: &str) -> Result<Appraisal, Invalid> {
        find(&self.events, "événement", word)
    }

    /// Notes d'une option, par exemple `share`.
    pub fn action(&self, word: &str) -> Result<Features, Invalid> {
        find(&self.actions, "action", word)
    }
}

fn check(word: &str, notes: Result<(), Invalid>) -> Result<(), Invalid> {
    notes.map_err(|error| Invalid(format!("{word} : {error}")))
}

fn find<T: Copy>(words: &BTreeMap<String, T>, kind: &str, word: &str) -> Result<T, Invalid> {
    words.get(word).copied().ok_or_else(|| {
        let known: Vec<_> = words.keys().map(String::as_str).collect();
        Invalid(format!(
            "{kind} absent du catalogue (mots connus : {})",
            known.join(", ")
        ))
    })
}
