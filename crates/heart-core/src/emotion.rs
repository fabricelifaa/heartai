//! Définition d'une émotion (contenu d'un fichier `emotion.toml`) et registre
//! des émotions actives.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Appraisal, AppraisalKey, FeatureKey, Invalid, Personality, Trait, check_range};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EmotionKind {
    /// Réaction qui retombe assez vite.
    Emotion,
    /// Tendance lente, liée au caractère.
    Drive,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub value: f64,
    #[serde(default)]
    pub traits: BTreeMap<Trait, f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gain {
    #[serde(default)]
    pub traits: BTreeMap<Trait, f64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    pub threshold: f64,
    pub hint: String,
}

/// Envie que l'émotion donne au-dessus d'un seuil.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImpulseRule {
    pub threshold: f64,
    /// Délai avant qu'une envie prise puisse revenir.
    pub cooldown_s: u64,
    pub intent: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmotionDef {
    pub api: u32,
    pub id: String,
    pub version: String,
    pub name: String,
    pub kind: EmotionKind,
    pub half_life_s: u64,
    /// Fichier du composant WebAssembly qui remplace le calcul de `delta`.
    pub wasm: Option<String>,
    pub baseline: Baseline,
    pub gain: Option<Gain>,
    pub appraisal: Option<BTreeMap<AppraisalKey, f64>>,
    pub decision: BTreeMap<FeatureKey, f64>,
    pub expression: Expression,
    pub impulse: Option<ImpulseRule>,
}

const MAX_NAME_CHARS: usize = 100;
const MAX_HINT_CHARS: usize = 200;
const HALF_LIFE_RANGE_S: std::ops::RangeInclusive<u64> = 60..=31_536_000;
const MAX_INTENT_CHARS: usize = 100;
const COOLDOWN_RANGE_S: std::ops::RangeInclusive<u64> = 3_600..=31_536_000;

impl EmotionDef {
    pub fn validate(&self) -> Result<(), Invalid> {
        let refuse = |message: String| Err(Invalid(message));

        if self.api != 1 {
            return refuse(format!("api doit valoir 1 (reçu : {})", self.api));
        }
        if !is_emotion_id(&self.id) {
            return refuse(format!(
                "id doit respecter ^[a-z][a-z0-9_]{{1,31}}$ (reçu : {:?})",
                self.id
            ));
        }
        if let Err(error) = semver::Version::parse(&self.version) {
            return refuse(format!("version doit suivre SemVer : {error}"));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_NAME_CHARS {
            return refuse(format!(
                "name doit faire de 1 à {MAX_NAME_CHARS} caractères"
            ));
        }
        if !HALF_LIFE_RANGE_S.contains(&self.half_life_s) {
            return refuse(format!(
                "half_life_s doit être compris entre {} et {} (reçu : {})",
                HALF_LIFE_RANGE_S.start(),
                HALF_LIFE_RANGE_S.end(),
                self.half_life_s
            ));
        }
        match &self.wasm {
            // Un simple nom de fichier : le composant reste dans le dossier du plugin.
            Some(file) if !is_plain_file_name(file) => {
                return refuse(format!(
                    "wasm doit être un nom de fichier en .wasm, sans chemin (reçu : {file:?})"
                ));
            }
            None if self.appraisal.is_none() || self.gain.is_none() => {
                return refuse(
                    "[appraisal] et [gain] sont obligatoires sans composant wasm".into(),
                );
            }
            _ => {}
        }

        check_range("baseline.value", self.baseline.value, 0.0, 1.0)?;
        check_coefficients("baseline.traits", &self.baseline.traits)?;
        if let Some(gain) = &self.gain {
            check_coefficients("gain.traits", &gain.traits)?;
        }
        if let Some(appraisal) = &self.appraisal {
            check_coefficients("appraisal", appraisal)?;
        }
        check_coefficients("decision", &self.decision)?;
        check_range("expression.threshold", self.expression.threshold, 0.0, 1.0)?;
        if self.expression.hint.chars().count() > MAX_HINT_CHARS {
            return refuse(format!(
                "expression.hint fait {MAX_HINT_CHARS} caractères au maximum"
            ));
        }
        if let Some(impulse) = &self.impulse {
            check_range("impulse.threshold", impulse.threshold, 0.0, 1.0)?;
            if !COOLDOWN_RANGE_S.contains(&impulse.cooldown_s) {
                return refuse(format!(
                    "impulse.cooldown_s doit être compris entre {} et {} (reçu : {})",
                    COOLDOWN_RANGE_S.start(),
                    COOLDOWN_RANGE_S.end(),
                    impulse.cooldown_s
                ));
            }
            if impulse.intent.trim().is_empty() || impulse.intent.chars().count() > MAX_INTENT_CHARS
            {
                return refuse(format!(
                    "impulse.intent doit faire de 1 à {MAX_INTENT_CHARS} caractères"
                ));
            }
        }
        Ok(())
    }
}

fn check_coefficients<K: fmt::Debug>(
    section: &str,
    coefficients: &BTreeMap<K, f64>,
) -> Result<(), Invalid> {
    coefficients
        .iter()
        .try_for_each(|(key, value)| check_range(&format!("{section}.{key:?}"), *value, -1.0, 1.0))
}

fn is_emotion_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (2..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

fn is_plain_file_name(file: &str) -> bool {
    file.len() > ".wasm".len()
        && file.ends_with(".wasm")
        && !file.starts_with('.')
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Données fournies à une règle qui remplace le calcul de `delta`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Context {
    pub appraisal: Appraisal,
    pub personality: Personality,
    pub intensity: f64,
    pub baseline: f64,
}

/// Calcul de `delta` fourni par un composant externe.
pub trait DeltaRule: Send + Sync {
    fn delta(&self, context: &Context) -> Result<f64, String>;
}

/// Émotion prête à être calculée.
pub struct Emotion {
    pub def: EmotionDef,
    /// Absente pour une émotion qui suit les formules du fichier TOML.
    pub rule: Option<Arc<dyn DeltaRule>>,
}

/// Émotions actives à une révision donnée, dans l'ordre alphabétique.
pub struct Registry {
    revision: i64,
    emotions: BTreeMap<String, Arc<Emotion>>,
}

impl Registry {
    pub fn new(revision: i64, emotions: impl IntoIterator<Item = Arc<Emotion>>) -> Self {
        Self {
            revision,
            emotions: emotions
                .into_iter()
                .map(|emotion| (emotion.def.id.clone(), emotion))
                .collect(),
        }
    }

    pub fn revision(&self) -> i64 {
        self.revision
    }

    pub fn emotions(&self) -> impl Iterator<Item = &Emotion> {
        self.emotions.values().map(Arc::as_ref)
    }
}
