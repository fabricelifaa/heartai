//! Personnalité, critères d'un événement et critères d'une option.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Invalid, check_range};

// Les variantes des trois énumérations suivent l'ordre alphabétique de leur
// nom sérialisé : c'est l'ordre des sommes imposé par le cahier des charges.

/// Trait de personnalité (modèle OCEAN).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trait {
    Agreeableness,
    Conscientiousness,
    Extraversion,
    Neuroticism,
    Openness,
}

/// Critère d'un événement perçu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppraisalKey {
    Fairness,
    Goal,
    Novelty,
    OtherGain,
    SelfGain,
    Threat,
}

/// Critère d'une option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKey {
    Effort,
    Fairness,
    Novelty,
    OtherGain,
    Risk,
    SelfGain,
}

impl FeatureKey {
    pub const ALL: [Self; 6] = [
        Self::Effort,
        Self::Fairness,
        Self::Novelty,
        Self::OtherGain,
        Self::Risk,
        Self::SelfGain,
    ];
}

/// Cinq traits entre 0 et 1, où 0,5 est neutre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Personality {
    pub openness: f64,
    pub conscientiousness: f64,
    pub extraversion: f64,
    pub agreeableness: f64,
    pub neuroticism: f64,
}

impl Personality {
    pub const NEUTRAL: Self = Self {
        openness: 0.5,
        conscientiousness: 0.5,
        extraversion: 0.5,
        agreeableness: 0.5,
        neuroticism: 0.5,
    };

    pub fn get(&self, key: Trait) -> f64 {
        match key {
            Trait::Agreeableness => self.agreeableness,
            Trait::Conscientiousness => self.conscientiousness,
            Trait::Extraversion => self.extraversion,
            Trait::Neuroticism => self.neuroticism,
            Trait::Openness => self.openness,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        check_range("openness", self.openness, 0.0, 1.0)?;
        check_range("conscientiousness", self.conscientiousness, 0.0, 1.0)?;
        check_range("extraversion", self.extraversion, 0.0, 1.0)?;
        check_range("agreeableness", self.agreeableness, 0.0, 1.0)?;
        check_range("neuroticism", self.neuroticism, 0.0, 1.0)
    }
}

/// Réglages d'un cœur, tels qu'écrits dans un fichier de profil : les cinq traits
/// et les deux réglages facultatifs, au même niveau.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "FlatProfile", into = "FlatProfile")]
pub struct Profile {
    pub personality: Personality,
    /// Dose de surprise, de 0 (aucune) à 1.
    pub unpredictability: f64,
    /// Autorise les envies.
    pub impulses: bool,
}

impl Profile {
    pub fn validate(&self) -> Result<(), Invalid> {
        self.personality.validate()?;
        check_range("unpredictability", self.unpredictability, 0.0, 1.0)
    }
}

impl From<Personality> for Profile {
    /// Profil sans surprise ni envie.
    fn from(personality: Personality) -> Self {
        Self {
            personality,
            unpredictability: 0.0,
            impulses: false,
        }
    }
}

/// Forme écrite d'un profil. `serde(flatten)` ne permettrait pas de refuser
/// une clé inconnue.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FlatProfile {
    openness: f64,
    conscientiousness: f64,
    extraversion: f64,
    agreeableness: f64,
    neuroticism: f64,
    #[serde(default)]
    unpredictability: f64,
    #[serde(default)]
    impulses: bool,
}

impl From<FlatProfile> for Profile {
    fn from(flat: FlatProfile) -> Self {
        Self {
            personality: Personality {
                openness: flat.openness,
                conscientiousness: flat.conscientiousness,
                extraversion: flat.extraversion,
                agreeableness: flat.agreeableness,
                neuroticism: flat.neuroticism,
            },
            unpredictability: flat.unpredictability,
            impulses: flat.impulses,
        }
    }
}

impl From<Profile> for FlatProfile {
    fn from(profile: Profile) -> Self {
        let p = profile.personality;
        Self {
            openness: p.openness,
            conscientiousness: p.conscientiousness,
            extraversion: p.extraversion,
            agreeableness: p.agreeableness,
            neuroticism: p.neuroticism,
            unpredictability: profile.unpredictability,
            impulses: profile.impulses,
        }
    }
}

/// Notes données à un événement. Un critère absent vaut 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Appraisal {
    /// Nuit à l'objectif (-1) ou l'aide (1).
    #[schemars(range(min = -1, max = 1))]
    pub goal: f64,
    /// Nouveauté.
    #[schemars(range(min = 0, max = 1))]
    pub novelty: f64,
    /// Danger perçu.
    #[schemars(range(min = 0, max = 1))]
    pub threat: f64,
    /// Injuste (-1) ou juste (1).
    #[schemars(range(min = -1, max = 1))]
    pub fairness: f64,
    /// Perte (-1) ou gain (1) pour soi.
    #[schemars(range(min = -1, max = 1))]
    pub self_gain: f64,
    /// Perte (-1) ou gain (1) pour autrui.
    #[schemars(range(min = -1, max = 1))]
    pub other_gain: f64,
}

impl Appraisal {
    pub fn get(&self, key: AppraisalKey) -> f64 {
        match key {
            AppraisalKey::Fairness => self.fairness,
            AppraisalKey::Goal => self.goal,
            AppraisalKey::Novelty => self.novelty,
            AppraisalKey::OtherGain => self.other_gain,
            AppraisalKey::SelfGain => self.self_gain,
            AppraisalKey::Threat => self.threat,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        check_range("goal", self.goal, -1.0, 1.0)?;
        check_range("novelty", self.novelty, 0.0, 1.0)?;
        check_range("threat", self.threat, 0.0, 1.0)?;
        check_range("fairness", self.fairness, -1.0, 1.0)?;
        check_range("self_gain", self.self_gain, -1.0, 1.0)?;
        check_range("other_gain", self.other_gain, -1.0, 1.0)
    }
}

/// Notes données à une option. Un critère absent vaut 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Features {
    /// Perte (-1) ou gain (1) pour soi.
    #[schemars(range(min = -1, max = 1))]
    pub self_gain: f64,
    /// Perte (-1) ou gain (1) pour autrui.
    #[schemars(range(min = -1, max = 1))]
    pub other_gain: f64,
    /// Injuste (-1) ou juste (1).
    #[schemars(range(min = -1, max = 1))]
    pub fairness: f64,
    /// Risque pris.
    #[schemars(range(min = 0, max = 1))]
    pub risk: f64,
    /// Nouveauté.
    #[schemars(range(min = 0, max = 1))]
    pub novelty: f64,
    /// Effort demandé.
    #[schemars(range(min = 0, max = 1))]
    pub effort: f64,
}

impl Features {
    pub fn get(&self, key: FeatureKey) -> f64 {
        match key {
            FeatureKey::Effort => self.effort,
            FeatureKey::Fairness => self.fairness,
            FeatureKey::Novelty => self.novelty,
            FeatureKey::OtherGain => self.other_gain,
            FeatureKey::Risk => self.risk,
            FeatureKey::SelfGain => self.self_gain,
        }
    }

    pub fn validate(&self) -> Result<(), Invalid> {
        check_range("self_gain", self.self_gain, -1.0, 1.0)?;
        check_range("other_gain", self.other_gain, -1.0, 1.0)?;
        check_range("fairness", self.fairness, -1.0, 1.0)?;
        check_range("risk", self.risk, 0.0, 1.0)?;
        check_range("novelty", self.novelty, 0.0, 1.0)?;
        check_range("effort", self.effort, 0.0, 1.0)
    }
}
