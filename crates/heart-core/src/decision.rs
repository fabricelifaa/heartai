//! Choix entre plusieurs options (section 3 du cahier des charges).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::Reading;
use crate::{EmotionDef, EmotionKind, FeatureKey, Features, Moment, Personality, Trait};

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

/// Gravité d'un choix.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stakes {
    #[default]
    Normal,
    /// Choix grave : le meilleur score gagne, sans tirage au sort.
    High,
}

impl Stakes {
    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OptionScore {
    pub id: String,
    pub score: f64,
    /// Chances d'être choisie, ou `null` s'il n'y a pas eu de tirage.
    pub probability: Option<f64>,
    /// Part du score due aux poids de départ et à la personnalité.
    pub personality: f64,
    /// Part du score due à chaque émotion.
    pub contributions: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    /// Option choisie, ou `null` si toutes sont bloquées. Un cœur imprévisible
    /// ne choisit pas toujours le meilleur score.
    pub recommendation: Option<String>,
    /// Écart entre les deux premières options, ou `null` s'il n'y en a qu'une.
    pub margin: Option<f64>,
    /// Scores dans l'ordre des options fournies.
    pub scores: Vec<OptionScore>,
    /// Options bloquées, exclues avant le calcul.
    pub excluded: Vec<String>,
    /// Nombre tiré entre 0 et 1, ou `null` s'il n'y a pas eu de tirage.
    pub draw: Option<f64>,
    /// Vrai si ce choix vient d'être fait : le même résultat est rendu.
    #[serde(default)]
    pub reused: bool,
}

/// Limite de l'influence totale des émotions sur un critère.
const MAX_EMOTION_WEIGHT: f64 = 1.5;
/// Ouverture du tirage pour une surprise de 1 et un cœur calme.
const TEMPERATURE: f64 = 0.6;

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
    personality: &Personality,
    intensities: &[(&'a EmotionDef, Reading)],
) -> Vec<Weight<'a>> {
    FeatureKey::ALL
        .into_iter()
        .map(|key| {
            let mut emotions: Vec<(&str, f64)> = intensities
                .iter()
                .map(|(def, reading)| {
                    let coefficient = def.decision.get(&key).copied().unwrap_or(0.0);
                    (def.id.as_str(), reading.seen * coefficient)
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

/// Classe les options et en choisit une. Sans surprise, ou pour un choix grave,
/// la meilleure gagne, et la première fournie en cas d'égalité. Sinon, le choix
/// est tiré au sort ; `seq` est le numéro de la décision dans le journal.
pub fn decide(moment: &Moment<'_>, options: &[Candidate], stakes: Stakes, seq: i64) -> Decision {
    let readings: Vec<_> = moment
        .registry
        .emotions()
        .map(|emotion| (&emotion.def, moment.read(emotion)))
        .collect();
    let weights = weights(&moment.profile.personality, &readings);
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
            probability: None,
            personality: 0.0,
            contributions: readings
                .iter()
                .map(|(def, _)| (def.id.clone(), 0.0))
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
    let mut recommendation = ranking.first().map(|best| best.id.clone());
    let margin = match ranking.as_slice() {
        [first, second, ..] => Some(first.score - second.score),
        _ => None,
    };
    let best_score = ranking.first().map(|best| best.score);
    let unpredictability = moment.profile.unpredictability;
    let mut draw = None;
    if let Some(best_score) = best_score
        && stakes.is_normal()
        && unpredictability > 0.0
    {
        let r = moment.seed.draw(seq);
        let temperature = TEMPERATURE * unpredictability * (1.0 + agitation(&readings));
        recommendation = pick(&mut scores, best_score, temperature, r);
        draw = Some(r);
    }
    Decision {
        recommendation,
        margin,
        scores,
        excluded,
        draw,
        reused: false,
    }
}

/// Plus grand écart d'une émotion à sa base. Les tendances lentes ne comptent pas.
fn agitation(readings: &[(&EmotionDef, Reading)]) -> f64 {
    readings
        .iter()
        .filter(|(def, _)| def.kind == EmotionKind::Emotion)
        .map(|(_, reading)| (reading.intensity - reading.base).abs())
        .fold(0.0, f64::max)
}

/// Écrit la probabilité de chaque option et renvoie celle que désigne `r`.
fn pick(scores: &mut [OptionScore], best_score: f64, temperature: f64, r: f64) -> Option<String> {
    // `libm` donne le même résultat sur toutes les plateformes.
    let weight = |score: f64| libm::exp((score - best_score) / temperature);
    let total: f64 = scores.iter().map(|option| weight(option.score)).sum();
    let mut cumulated = 0.0;
    let mut chosen = None;
    for option in scores {
        let probability = weight(option.score) / total;
        option.probability = Some(probability);
        // Les arrondis peuvent laisser la somme juste sous 1 : dans ce cas, la
        // dernière option possible est gardée.
        if cumulated <= r && probability > 0.0 {
            chosen = Some(option.id.clone());
        }
        cumulated += probability;
    }
    chosen
}
