//! Choix entre plusieurs options (section 3 du cahier des charges).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::current;
use crate::{FeatureKey, Features, Personality, Registry, States, Trait};

/// Option soumise à la décision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    /// Identifiant unique de l'option dans cet appel.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    #[schemars(length(min = 1, max = 100))]
    pub label: String,
    #[serde(default)]
    pub features: Features,
    /// Option interdite, dangereuse ou contraire à la demande.
    #[serde(default)]
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OptionScore {
    pub id: String,
    pub score: f64,
    /// Part du score due aux poids de départ et à la personnalité.
    pub personality: f64,
    /// Part du score due à chaque émotion.
    pub contributions: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    /// Option recommandée, ou `null` si toutes sont bloquées.
    pub recommendation: Option<String>,
    /// Écart entre les deux premières options, ou `null` s'il n'y en a qu'une.
    pub margin: Option<f64>,
    /// Scores dans l'ordre des options fournies.
    pub scores: Vec<OptionScore>,
    /// Options bloquées, exclues avant le calcul.
    pub excluded: Vec<String>,
}

/// Limite de l'influence totale des émotions sur un critère.
const MAX_EMOTION_WEIGHT: f64 = 1.5;

/// Poids de départ (`W0`) et effet des traits (`T`) pour un critère.
fn personality_weight(key: FeatureKey, personality: &Personality) -> f64 {
    let (start, traits): (f64, &[(Trait, f64)]) = match key {
        FeatureKey::Effort => (-0.30, &[(Trait::Conscientiousness, 0.30)]),
        FeatureKey::Fairness => (0.40, &[(Trait::Conscientiousness, 0.40)]),
        FeatureKey::Novelty => (0.20, &[(Trait::Openness, 0.60)]),
        FeatureKey::OtherGain => (0.50, &[(Trait::Agreeableness, 0.80)]),
        FeatureKey::Risk => (
            -0.50,
            &[(Trait::Extraversion, 0.30), (Trait::Neuroticism, -0.80)],
        ),
        FeatureKey::SelfGain => (0.50, &[(Trait::Agreeableness, -0.40)]),
    };
    let effect: f64 = traits
        .iter()
        .map(|(key, value)| value * (personality.get(*key) - 0.5))
        .sum();
    start + effect
}

/// Poids d'un critère, avec le détail par émotion.
struct Weight<'a> {
    key: FeatureKey,
    personality: f64,
    emotions: Vec<(&'a str, f64)>,
    /// Somme des émotions, bornée.
    emotion_total: f64,
}

fn weights<'a>(
    registry: &'a Registry,
    personality: &Personality,
    states: &States,
    now_ms: i64,
) -> Vec<Weight<'a>> {
    let intensities: Vec<_> = registry
        .emotions()
        .map(|emotion| {
            let (_, intensity) = current(emotion, personality, states, now_ms);
            (&emotion.def, intensity)
        })
        .collect();
    FeatureKey::ALL
        .into_iter()
        .map(|key| {
            let mut emotions: Vec<(&str, f64)> = intensities
                .iter()
                .map(|(def, intensity)| {
                    let coefficient = def.decision.get(&key).copied().unwrap_or(0.0);
                    (def.id.as_str(), intensity * coefficient)
                })
                .collect();
            let sum: f64 = emotions.iter().map(|(_, weight)| weight).sum();
            let emotion_total = sum.clamp(-MAX_EMOTION_WEIGHT, MAX_EMOTION_WEIGHT);
            if emotion_total != sum {
                // La borne est répartie au prorata, pour que les contributions
                // affichées expliquent exactement le score.
                for (_, weight) in &mut emotions {
                    *weight *= emotion_total / sum;
                }
            }
            Weight {
                key,
                personality: personality_weight(key, personality),
                emotions,
                emotion_total,
            }
        })
        .collect()
}

/// Classe les options et recommande la meilleure. En cas d'égalité, la
/// première fournie gagne.
pub fn decide(
    registry: &Registry,
    personality: &Personality,
    states: &States,
    options: &[Candidate],
    now_ms: i64,
) -> Decision {
    let weights = weights(registry, personality, states, now_ms);
    let mut scores = Vec::new();
    let mut excluded = Vec::new();
    for option in options {
        if option.blocked {
            excluded.push(option.id.clone());
            continue;
        }
        let mut result = OptionScore {
            id: option.id.clone(),
            score: 0.0,
            personality: 0.0,
            contributions: registry
                .emotions()
                .map(|emotion| (emotion.def.id.clone(), 0.0))
                .collect(),
        };
        for weight in &weights {
            let feature = option.features.get(weight.key);
            result.score += (weight.personality + weight.emotion_total) * feature;
            result.personality += weight.personality * feature;
            for (id, value) in &weight.emotions {
                if let Some(total) = result.contributions.get_mut(*id) {
                    *total += value * feature;
                }
            }
        }
        scores.push(result);
    }

    let mut ranking: Vec<&OptionScore> = scores.iter().collect();
    // Tri stable : l'ordre fourni départage les égalités.
    ranking.sort_by(|a, b| b.score.total_cmp(&a.score));
    let recommendation = ranking.first().map(|best| best.id.clone());
    let margin = match ranking.as_slice() {
        [first, second, ..] => Some(first.score - second.score),
        _ => None,
    };
    Decision {
        recommendation,
        margin,
        scores,
        excluded,
    }
}
