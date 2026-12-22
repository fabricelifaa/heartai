//! Tests d'acceptation 1 et 2 du cahier des charges, et propriétés.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use heart_core::{
    Appraisal, Candidate, Emotion, EmotionDef, EmotionState, Features, Personality, Registry,
    States, decay, decide, feel, mood,
};
use proptest::prelude::*;

const HOUR_MS: i64 = 3_600_000;
const TOLERANCE: f64 = 1e-4;

fn registry() -> Registry {
    let sources = [
        include_str!("../../../emotions/anger/emotion.toml"),
        include_str!("../../../emotions/curiosity/emotion.toml"),
        include_str!("../../../emotions/fear/emotion.toml"),
        include_str!("../../../emotions/joy/emotion.toml"),
        include_str!("../../../emotions/selfishness/emotion.toml"),
    ];
    Registry::new(
        1,
        sources.into_iter().map(|source| {
            let def: EmotionDef = toml::from_str(source).unwrap();
            def.validate().unwrap();
            Arc::new(Emotion { def, rule: None })
        }),
    )
}

fn alba() -> Personality {
    toml::from_str(include_str!("../../../examples/profiles/companion.toml")).unwrap()
}

fn rex() -> Personality {
    toml::from_str(include_str!(
        "../../../examples/profiles/game-character.toml"
    ))
    .unwrap()
}

fn option(id: &str, features: Features) -> Candidate {
    Candidate {
        id: id.into(),
        label: id.into(),
        features,
        blocked: false,
    }
}

fn share_or_keep() -> Vec<Candidate> {
    vec![
        option(
            "partager",
            Features {
                self_gain: 0.3,
                other_gain: 0.8,
                fairness: 0.6,
                effort: 0.1,
                ..Default::default()
            },
        ),
        option(
            "garder",
            Features {
                self_gain: 0.9,
                other_gain: -0.4,
                fairness: -0.5,
                risk: 0.1,
                ..Default::default()
            },
        ),
    ]
}

fn explore_or_stay() -> Vec<Candidate> {
    vec![
        option(
            "explorer",
            Features {
                self_gain: 0.5,
                novelty: 0.9,
                risk: 0.6,
                effort: 0.4,
                ..Default::default()
            },
        ),
        option(
            "rester",
            Features {
                self_gain: 0.2,
                novelty: 0.1,
                risk: 0.05,
                effort: 0.1,
                ..Default::default()
            },
        ),
    ]
}

#[track_caller]
fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "obtenu {actual}, attendu {expected}"
    );
}

#[test]
fn test_1_two_personalities_two_decisions() {
    for (personality, share, keep, choice) in [
        (alba(), 1.0854, -0.2470, "partager"),
        (rex(), 0.5144, 0.8219, "garder"),
    ] {
        let result = decide(
            &registry(),
            &personality,
            &States::new(),
            &share_or_keep(),
            0,
        );
        close(result.scores[0].score, share);
        close(result.scores[1].score, keep);
        close(result.margin.unwrap(), (share - keep).abs());
        assert_eq!(result.recommendation.as_deref(), Some(choice));
    }
}

#[test]
fn test_2_fear_changes_the_decision_then_fades() {
    let registry = registry();
    let event = Appraisal {
        goal: -0.4,
        threat: 0.9,
        ..Default::default()
    };
    let check =
        |personality: &Personality, states: &States, now, expected: (f64, f64, f64, &str)| {
            let fear = mood(&registry, personality, states, now)
                .emotions
                .into_iter()
                .find(|e| e.id == "fear")
                .unwrap();
            close(fear.intensity, expected.0);
            let result = decide(&registry, personality, states, &explore_or_stay(), now);
            close(result.scores[0].score, expected.1);
            close(result.scores[1].score, expected.2);
            assert_eq!(result.recommendation.as_deref(), Some(expected.3));
        };

    let alba = alba();
    check(
        &alba,
        &States::new(),
        0,
        (0.0400, 0.5442, 0.1096, "explorer"),
    );
    let after = feel(&registry, &alba, &States::new(), &event, 0).states;
    check(&alba, &after, 0, (0.7254, -0.1130, 0.0513, "rester"));
    check(&alba, &after, HOUR_MS, (0.3827, 0.1866, 0.0767, "explorer"));

    let rex = rex();
    check(
        &rex,
        &States::new(),
        0,
        (0.1300, 0.5301, 0.2276, "explorer"),
    );
    let after = feel(&registry, &rex, &States::new(), &event, 0).states;
    check(&rex, &after, 0, (0.9287, -0.1862, 0.1659, "rester"));
    check(&rex, &after, HOUR_MS, (0.5293, 0.1486, 0.1935, "rester"));
    check(
        &rex,
        &after,
        8 * HOUR_MS,
        (0.1331, 0.5153, 0.2258, "explorer"),
    );
}

#[test]
fn blocked_options_are_excluded_before_scoring() {
    let mut options = share_or_keep();
    options[0].blocked = true;
    let result = decide(&registry(), &alba(), &States::new(), &options, 0);
    assert_eq!(result.recommendation.as_deref(), Some("garder"));
    assert_eq!(result.excluded, ["partager"]);
    assert_eq!(result.scores.len(), 1);
    assert_eq!(result.margin, None);

    options[1].blocked = true;
    let result = decide(&registry(), &alba(), &States::new(), &options, 0);
    assert_eq!(result.recommendation, None);
    assert!(result.scores.is_empty());
}

#[test]
fn first_option_wins_a_tie() {
    let same = Features {
        self_gain: 0.5,
        ..Default::default()
    };
    let options = vec![option("b", same), option("a", same)];
    let result = decide(&registry(), &alba(), &States::new(), &options, 0);
    assert_eq!(result.recommendation.as_deref(), Some("b"));
    assert_eq!(result.margin, Some(0.0));
}

#[test]
fn many_emotions_cannot_overwhelm_the_personality() {
    let base: EmotionDef =
        toml::from_str(include_str!("../../../emotions/fear/emotion.toml")).unwrap();
    let registry = Registry::new(
        1,
        (0..50).map(|i| {
            let mut def = base.clone();
            def.id = format!("fear_{i:02}");
            Arc::new(Emotion { def, rule: None })
        }),
    );
    let states: States = registry
        .emotions()
        .map(|e| {
            (
                e.def.id.clone(),
                EmotionState {
                    intensity: 1.0,
                    updated_ms: 0,
                },
            )
        })
        .collect();
    let risky = option(
        "risque",
        Features {
            risk: 1.0,
            ..Default::default()
        },
    );
    let neutral = Personality::NEUTRAL;
    let result = decide(&registry, &neutral, &states, &[risky], 0);
    close(result.scores[0].score, -0.5 - 1.5);
    // Les contributions affichées tiennent compte de la borne.
    close(result.scores[0].contributions.values().sum(), -1.5);
}

#[test]
fn at_most_two_dominant_emotions_sorted_by_excess() {
    let registry = registry();
    let state = |intensity| EmotionState {
        intensity,
        updated_ms: 0,
    };
    let states: States = BTreeMap::from([
        ("anger".into(), state(0.40)),     // écart 0,05
        ("fear".into(), state(0.90)),      // écart 0,50
        ("joy".into(), state(0.70)),       // écart 0,20
        ("curiosity".into(), state(0.10)), // sous le seuil
    ]);
    let mood = mood(&registry, &alba(), &states, 0);
    assert_eq!(mood.dominant, ["fear", "joy"]);
    assert_eq!(mood.tone_hints.len(), 2);
}

#[test]
fn a_clock_going_backwards_does_not_decay() {
    let registry = registry();
    let states: States = BTreeMap::from([(
        "fear".into(),
        EmotionState {
            intensity: 0.8,
            updated_ms: HOUR_MS,
        },
    )]);
    let mood = mood(&registry, &alba(), &states, 0);
    let fear = mood.emotions.iter().find(|e| e.id == "fear").unwrap();
    assert_eq!(fear.intensity, 0.8);
}

#[test]
fn invalid_emotion_files_are_rejected() {
    let good = include_str!("../../../examples/emotions/sadness/emotion.toml");
    let parse = |source: &str| -> Result<(), String> {
        let def: EmotionDef = toml::from_str(source).map_err(|e| e.to_string())?;
        def.validate().map_err(|e| e.to_string())
    };
    assert_eq!(parse(good), Ok(()));
    let long_hint = format!("hint = \"{}\"", "é".repeat(201));
    for (from, to) in [
        ("api = 1", "api = 2"),
        ("version = \"1.0.0\"", "version = \"1.0\""),
        ("id = \"sadness\"", "id = \"Sadness\""),
        ("id = \"sadness\"", "id = \"s\""),
        ("id = \"sadness\"", "id = \"9sad\""),
        ("half_life_s = 21600", "half_life_s = 59"),
        ("half_life_s = 21600", "half_life_s = 31536001"),
        ("value = 0.10", "value = 1.1"),
        ("value = 0.10", "value = nan"),
        ("goal = -0.60", "goal = -1.01"),
        ("goal = -0.60", "goal = inf"),
        ("goal = -0.60", "gaol = -0.60"),
        ("threshold = 0.40", "threshold = -0.1"),
        ("api = 1", "api = 1\ncouleur = \"bleu\""),
        ("api = 1", "api = 1\nwasm = \"../evil.wasm\""),
        ("[gain]\ntraits = { neuroticism = 0.50 }", ""),
        (
            "hint = \"Ton plus calme et plus lent, sans plainte.\"",
            &long_hint,
        ),
    ] {
        // Les fichiers peuvent être en CRLF sous Windows.
        let source = good.replace("\r\n", "\n").replacen(from, to, 1);
        assert_ne!(source, good, "remplacement sans effet : {from}");
        assert!(parse(&source).is_err(), "accepté à tort : {to}");
    }
}

#[test]
fn out_of_range_scores_are_refused() {
    let bad = Appraisal {
        threat: -0.1,
        ..Default::default()
    };
    assert!(bad.validate().is_err());
    let bad = Appraisal {
        goal: f64::NAN,
        ..Default::default()
    };
    assert!(bad.validate().is_err());
    let bad = Features {
        risk: 1.01,
        ..Default::default()
    };
    assert!(bad.validate().is_err());
}

fn unit() -> impl Strategy<Value = f64> {
    0.0..=1.0
}

fn signed() -> impl Strategy<Value = f64> {
    -1.0..=1.0
}

prop_compose! {
    fn any_personality()(o in unit(), c in unit(), e in unit(), a in unit(), n in unit()) -> Personality {
        Personality {
            openness: o,
            conscientiousness: c,
            extraversion: e,
            agreeableness: a,
            neuroticism: n,
        }
    }
}

prop_compose! {
    fn any_appraisal()(
        goal in signed(), novelty in unit(), threat in unit(),
        fairness in signed(), self_gain in signed(), other_gain in signed(),
    ) -> Appraisal {
        Appraisal { goal, novelty, threat, fairness, self_gain, other_gain }
    }
}

proptest! {
    #[test]
    fn intensities_stay_between_0_and_1(
        personality in any_personality(),
        events in prop::collection::vec((any_appraisal(), 0i64..10 * HOUR_MS), 1..40),
    ) {
        let registry = registry();
        let mut states = States::new();
        let mut now = 0;
        for (event, wait) in events {
            now += wait;
            let outcome = feel(&registry, &personality, &states, &event, now);
            for change in outcome.changes.values() {
                prop_assert!((0.0..=1.0).contains(&change.before));
                prop_assert!((0.0..=1.0).contains(&change.after));
            }
            states = outcome.states;
        }
    }

    #[test]
    fn decay_is_additive(
        base in unit(),
        x0 in unit(),
        half_life in 60u64..=31_536_000,
        a in 0i64..1_000_000_000,
        b in 0i64..1_000_000_000,
    ) {
        let at_once = decay(base, x0, half_life, a + b);
        let in_two_steps = decay(base, decay(base, x0, half_life, a), half_life, b);
        prop_assert!((at_once - in_two_steps).abs() < 1e-12);
    }
}
