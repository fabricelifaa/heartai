//! Base, oubli et réaction des émotions (section 3 du cahier des charges).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    Appraisal, Context, Emotion, EmotionDef, EmotionKind, Personality, Profile, Registry, Seed,
    Trait,
};

/// État enregistré d'une émotion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmotionState {
    pub intensity: f64,
    pub updated_ms: i64,
}

/// États enregistrés d'un cœur. Une émotion absente est à sa base.
pub type States = BTreeMap<String, EmotionState>;

/// Effet d'un événement sur une émotion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    /// Intensité juste avant l'événement, oubli compris.
    pub before: f64,
    /// Intensité juste après l'événement.
    pub after: f64,
}

/// Composant qui a échoué : son `delta` a été compté comme nul.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    pub emotion: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeelOutcome {
    pub changes: BTreeMap<String, Change>,
    /// État complet après l'événement, émotions débranchées comprises.
    pub states: States,
    /// Plus forte variation d'intensité, en valeur absolue.
    pub salience: f64,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EmotionView {
    pub id: String,
    pub name: String,
    pub kind: EmotionKind,
    /// Intensité vue en ce moment, avec la petite variation d'humeur d'un cœur
    /// imprévisible.
    pub intensity: f64,
    /// Valeur vers laquelle l'intensité revient avec le temps.
    pub baseline: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mood {
    pub emotions: Vec<EmotionView>,
    /// Identifiants des émotions au-dessus de leur seuil, deux au plus.
    pub dominant: Vec<String>,
    /// Conseils de ton des émotions dominantes, dans le même ordre.
    pub tone_hints: Vec<String>,
}

const MAX_DOMINANT: usize = 2;

pub(crate) fn trait_sum(coefficients: &BTreeMap<Trait, f64>, personality: &Personality) -> f64 {
    coefficients
        .iter()
        .map(|(key, value)| value * (personality.get(*key) - 0.5))
        .sum()
}

/// Intensité au repos d'une émotion pour une personnalité.
pub fn base(def: &EmotionDef, personality: &Personality) -> f64 {
    (def.baseline.value + trait_sum(&def.baseline.traits, personality)).clamp(0.0, 1.0)
}

/// Retour progressif de `x0` vers `base` après `elapsed_ms` millisecondes.
pub fn decay(base: f64, x0: f64, half_life_s: u64, elapsed_ms: i64) -> f64 {
    let elapsed_s = elapsed_ms.max(0) as f64 / 1000.0;
    // `libm` donne le même résultat sur toutes les plateformes.
    let remaining = libm::exp2(-elapsed_s / half_life_s as f64);
    (base + (x0 - base) * remaining).clamp(0.0, 1.0)
}

/// Base et intensité d'une émotion à l'instant `now_ms`.
fn current(
    emotion: &Emotion,
    personality: &Personality,
    states: &States,
    now_ms: i64,
) -> (f64, f64) {
    let base = base(&emotion.def, personality);
    let intensity = states.get(&emotion.def.id).map_or(base, |state| {
        decay(
            base,
            state.intensity,
            emotion.def.half_life_s,
            now_ms.saturating_sub(state.updated_ms),
        )
    });
    (base, intensity)
}

/// Un cœur à un instant donné, avec tout ce qu'il faut pour le lire.
#[derive(Clone, Copy)]
pub struct Moment<'a> {
    pub registry: &'a Registry,
    pub profile: &'a Profile,
    pub seed: &'a Seed,
    pub states: &'a States,
    pub now_ms: i64,
}

pub(crate) struct Reading {
    pub base: f64,
    /// Intensité calculée, la seule à être enregistrée.
    pub intensity: f64,
    /// Intensité avec l'humeur du moment.
    pub seen: f64,
}

impl Moment<'_> {
    pub(crate) fn read(&self, emotion: &Emotion) -> Reading {
        let personality = &self.profile.personality;
        let (base, intensity) = current(emotion, personality, self.states, self.now_ms);
        let seen = self.seed.seen(
            &emotion.def.id,
            intensity,
            self.profile.unpredictability,
            self.now_ms,
        );
        Reading {
            base,
            intensity,
            seen,
        }
    }
}

fn delta(emotion: &Emotion, context: &Context) -> Result<f64, String> {
    let raw = match &emotion.rule {
        Some(rule) => {
            let value = rule.delta(context)?;
            if !value.is_finite() {
                return Err("le composant a renvoyé une valeur non finie".into());
            }
            value
        }
        None => {
            let traits = emotion.def.gain.as_ref().map(|gain| &gain.traits);
            let gain =
                (1.0 + traits.map_or(0.0, |t| trait_sum(t, &context.personality))).clamp(0.25, 2.0);
            let reaction: f64 = emotion
                .def
                .appraisal
                .iter()
                .flatten()
                .map(|(key, value)| value * context.appraisal.get(*key))
                .sum();
            gain * reaction
        }
    };
    Ok(raw.clamp(-1.0, 1.0))
}

/// Applique un événement à toutes les émotions actives.
pub fn feel(
    registry: &Registry,
    personality: &Personality,
    states: &States,
    appraisal: &Appraisal,
    now_ms: i64,
) -> FeelOutcome {
    let mut outcome = FeelOutcome {
        changes: BTreeMap::new(),
        states: states.clone(),
        salience: 0.0,
        warnings: Vec::new(),
    };
    for emotion in registry.emotions() {
        let id = &emotion.def.id;
        let (baseline, before) = current(emotion, personality, states, now_ms);
        let context = Context {
            appraisal: *appraisal,
            personality: *personality,
            intensity: before,
            baseline,
        };
        let delta = delta(emotion, &context).unwrap_or_else(|message| {
            outcome.warnings.push(Warning {
                emotion: id.clone(),
                message,
            });
            0.0
        });
        let room = if delta > 0.0 { 1.0 - before } else { before };
        let after = (before + delta * room).clamp(0.0, 1.0);
        outcome.salience = outcome.salience.max((after - before).abs());
        outcome.changes.insert(id.clone(), Change { before, after });
        outcome.states.insert(
            id.clone(),
            EmotionState {
                intensity: after,
                updated_ms: now_ms,
            },
        );
    }
    outcome
}

/// Humeur du moment. Une lecture ne modifie rien.
pub fn mood(moment: &Moment<'_>) -> Mood {
    let mut emotions = Vec::new();
    let mut above = Vec::new();
    for emotion in moment.registry.emotions() {
        let Reading {
            base: baseline,
            seen: intensity,
            ..
        } = moment.read(emotion);
        let excess = intensity - emotion.def.expression.threshold;
        if excess > 0.0 {
            above.push((excess, &emotion.def));
        }
        emotions.push(EmotionView {
            id: emotion.def.id.clone(),
            name: emotion.def.name.clone(),
            kind: emotion.def.kind,
            intensity,
            baseline,
        });
    }
    // Tri stable : à écart égal, l'ordre alphabétique est conservé.
    above.sort_by(|a, b| b.0.total_cmp(&a.0));
    above.truncate(MAX_DOMINANT);
    Mood {
        emotions,
        dominant: above.iter().map(|(_, def)| def.id.clone()).collect(),
        tone_hints: above
            .iter()
            .map(|(_, def)| def.expression.hint.clone())
            .collect(),
    }
}
