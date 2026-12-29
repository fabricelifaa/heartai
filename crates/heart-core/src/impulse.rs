//! Envies : ce qu'un cœur propose de lui-même quand un besoin est assez fort.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Moment;

/// Envie prête à être montrée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Impulse {
    /// Identifiant de l'émotion à l'origine de l'envie.
    pub emotion: String,
    pub intent: String,
    pub intensity: f64,
}

/// Envie du moment, ou rien. `taken` donne la date de la dernière envie prise
/// pour chaque émotion. À dépassement égal, l'ordre alphabétique départage.
pub fn impulse(moment: &Moment<'_>, taken: &BTreeMap<String, i64>) -> Option<Impulse> {
    if !moment.profile.impulses {
        return None;
    }
    let mut best: Option<(f64, Impulse)> = None;
    for emotion in moment.registry.emotions() {
        let def = &emotion.def;
        let Some(rule) = &def.impulse else {
            continue;
        };
        let resting = taken.get(&def.id).is_some_and(|at_ms| {
            let elapsed_ms = i128::from(moment.now_ms) - i128::from(*at_ms);
            elapsed_ms < i128::from(rule.cooldown_s) * 1000
        });
        let intensity = moment.read(emotion).seen;
        let excess = intensity - rule.threshold;
        if resting || excess <= 0.0 || best.as_ref().is_some_and(|(top, _)| excess <= *top) {
            continue;
        }
        let impulse = Impulse {
            emotion: def.id.clone(),
            intent: rule.intent.clone(),
            intensity,
        };
        best = Some((excess, impulse));
    }
    best.map(|(_, impulse)| impulse)
}
