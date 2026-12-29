//! Tests d'acceptation 1, 2 et 4 du cahier des charges, et propriétés.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use heart_core::{
    Appraisal, Candidate, Decision, Emotion, EmotionDef, EmotionState, Features, Impulse, Moment,
    Mood, Personality, Profile, Registry, Seed, Stakes, States, decay, feel, impulse,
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
    profile(include_str!("../../../examples/profiles/companion.toml")).personality
}

fn rex() -> Personality {
    profile(include_str!(
        "../../../examples/profiles/game-character.toml"
    ))
    .personality
}

fn profile(source: &str) -> Profile {
    let profile: Profile = toml::from_str(source).unwrap();
    profile.validate().unwrap();
    profile
}

const SEED: Seed = Seed([0; 32]);

/// Humeur d'un cœur sans surprise.
fn mood(registry: &Registry, personality: &Personality, states: &States, now_ms: i64) -> Mood {
    heart_core::mood(&Moment {
        registry,
        profile: &(*personality).into(),
        seed: &SEED,
        states,
        now_ms,
    })
}

/// Décision d'un cœur sans surprise.
fn decide(
    registry: &Registry,
    personality: &Personality,
    states: &States,
    options: &[Candidate],
    now_ms: i64,
) -> Decision {
    let moment = Moment {
        registry,
        profile: &(*personality).into(),
        seed: &SEED,
        states,
        now_ms,
    };
    heart_core::decide(&moment, options, Stakes::Normal, 1)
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

/// 2026-01-01T00:00:00Z, départ du test 4.
const TEST_4_MS: i64 = 1_767_225_600_000;

/// Choix du test 1 par un cœur au repos, avec cette dose de surprise.
fn surprise(personality: Personality, amount: f64, stakes: Stakes, seq: i64, now: i64) -> Decision {
    let profile = Profile {
        unpredictability: amount,
        ..personality.into()
    };
    let moment = Moment {
        registry: &registry(),
        profile: &profile,
        seed: &SEED,
        states: &States::new(),
        now_ms: now,
    };
    heart_core::decide(&moment, &share_or_keep(), stakes, seq)
}

#[test]
fn test_4_surprising_but_true_to_character() {
    let registry = registry();
    let options = share_or_keep();
    let states = States::new();
    for (amount, alba_shares, rex_shares) in [
        (0.0, 10_000, 0),
        (0.3, 9_994, 1_501),
        (0.6, 9_750, 2_920),
        (1.0, 8_980, 3_728),
    ] {
        for (personality, expected) in [(alba(), alba_shares), (rex(), rex_shares)] {
            let profile = Profile {
                unpredictability: amount,
                ..personality.into()
            };
            let shares = (1..=10_000)
                .filter(|seq| {
                    let moment = Moment {
                        registry: &registry,
                        profile: &profile,
                        seed: &SEED,
                        states: &states,
                        now_ms: TEST_4_MS + (seq - 1) * HOUR_MS,
                    };
                    let choice = heart_core::decide(&moment, &options, Stakes::Normal, *seq);
                    choice.recommendation.as_deref() == Some("partager")
                })
                .count();
            assert_eq!(shares, expected, "surprise {amount}");
        }
    }
}

#[test]
fn test_4_a_draw_can_be_explained() {
    for (seq, r, choice) in [(2, 0.0229, "partager"), (1, 0.6221, "garder")] {
        let result = surprise(rex(), 0.6, Stakes::Normal, seq, 1_767_236_400_000);
        close(result.scores[0].score, 0.5155);
        close(result.scores[1].score, 0.8021);
        close(result.scores[0].probability.unwrap(), 0.3109);
        close(result.scores[1].probability.unwrap(), 1.0 - 0.3109);
        close(result.draw.unwrap(), r);
        assert_eq!(result.recommendation.as_deref(), Some(choice));
    }
}

#[test]
fn a_serious_choice_is_never_drawn() {
    for seq in 1..=200 {
        let now = TEST_4_MS + seq * HOUR_MS;
        let result = surprise(rex(), 1.0, Stakes::High, seq, now);
        assert_eq!(result.recommendation.as_deref(), Some("garder"));
        assert_eq!((result.draw, result.scores[0].probability), (None, None));
    }
}

#[test]
fn blocked_options_are_never_drawn() {
    let mut options = share_or_keep();
    options[1].blocked = true;
    let profile = Profile {
        unpredictability: 1.0,
        ..rex().into()
    };
    let registry = registry();
    let states = States::new();
    let moment = Moment {
        registry: &registry,
        profile: &profile,
        seed: &SEED,
        states: &states,
        now_ms: TEST_4_MS,
    };
    for seq in 1..=200 {
        let result = heart_core::decide(&moment, &options, Stakes::Normal, seq);
        assert_eq!(result.recommendation.as_deref(), Some("partager"));
        assert_eq!(result.scores[0].probability, Some(1.0));
    }
    options[0].blocked = true;
    let result = heart_core::decide(&moment, &options, Stakes::Normal, 1);
    assert_eq!((result.recommendation, result.draw), (None, None));
}

#[test]
fn agitation_opens_the_draw() {
    let registry = registry();
    let profile = Profile {
        unpredictability: 0.3,
        ..alba().into()
    };
    // Température du tirage, déduite des scores et des probabilités affichés.
    let spread = |states: &States| {
        let moment = Moment {
            registry: &registry,
            profile: &profile,
            seed: &SEED,
            states,
            now_ms: 0,
        };
        let result = heart_core::decide(&moment, &share_or_keep(), Stakes::Normal, 1);
        let odds = result.scores[0].probability.unwrap() / result.scores[1].probability.unwrap();
        // T = écart / ln(rapport des probabilités)
        (result.scores[0].score - result.scores[1].score) / odds.ln()
    };
    close(spread(&States::new()), 0.6 * 0.3);
    let state = |intensity| EmotionState {
        intensity,
        updated_ms: 0,
    };
    // Base de la peur d'Alba : 0,04. L'égoïsme, tendance lente, ne compte pas.
    let agitated = BTreeMap::from([
        ("fear".into(), state(0.54)),
        ("selfishness".into(), state(1.0)),
    ]);
    close(spread(&agitated), 0.6 * 0.3 * 1.5);
}

#[test]
fn the_mood_varies_slowly_around_the_real_intensity() {
    let registry = registry();
    let states = States::new();
    let joy = |amount: f64, now_ms| {
        let profile = Profile {
            unpredictability: amount,
            ..alba().into()
        };
        let mood = heart_core::mood(&Moment {
            registry: &registry,
            profile: &profile,
            seed: &SEED,
            states: &states,
            now_ms,
        });
        mood.emotions
            .iter()
            .find(|e| e.id == "joy")
            .unwrap()
            .intensity
    };
    let base = joy(0.0, 0);
    let mut varied = false;
    for minute in 0..5_000 {
        let now = TEST_4_MS + minute * 60_000;
        let seen = joy(1.0, now);
        assert!((seen - base).abs() <= 0.15 + 1e-12);
        assert!((seen - joy(1.0, now + 60_000)).abs() < 0.002);
        varied |= (seen - base).abs() > 0.05;
    }
    assert!(varied);
}

#[test]
fn the_strongest_impulse_wins_and_then_rests() {
    let source = include_str!("../../../examples/emotions/boredom/emotion.toml");
    let boredom: EmotionDef = toml::from_str(source).unwrap();
    boredom.validate().unwrap();
    let mut solitude = boredom.clone();
    solitude.id = "solitude".into();
    solitude.impulse.as_mut().unwrap().threshold = 0.5;
    let registry = Registry::new(
        1,
        [boredom, solitude].map(|def| Arc::new(Emotion { def, rule: None })),
    );
    let states = States::new();
    let next = |impulses, taken: &[(&str, i64)], now_ms| -> Option<Impulse> {
        let profile = Profile {
            impulses,
            ..alba().into()
        };
        let moment = Moment {
            registry: &registry,
            profile: &profile,
            seed: &SEED,
            states: &states,
            now_ms,
        };
        let taken = taken.iter().map(|(id, at)| ((*id).into(), *at)).collect();
        impulse(&moment, &taken)
    };
    let id = |impulse: Option<Impulse>| impulse.map(|i| i.emotion);
    assert_eq!(next(false, &[], 0), None);
    assert_eq!(id(next(true, &[], 0)).as_deref(), Some("solitude"));
    let taken = [("solitude", 0)];
    assert_eq!(id(next(true, &taken, 1)).as_deref(), Some("boredom"));
    let taken = [("solitude", 0), ("boredom", 1)];
    assert_eq!(next(true, &taken, 6 * HOUR_MS - 1), None);
    let ready = next(true, &taken, 6 * HOUR_MS);
    assert_eq!(id(ready).as_deref(), Some("solitude"));
}

#[test]
fn invalid_impulses_are_rejected() {
    let good = include_str!("../../../examples/emotions/boredom/emotion.toml");
    let long = format!("intent = \"{}\"", "é".repeat(101));
    for (from, to) in [
        ("threshold = 0.65", "threshold = 1.1"),
        ("cooldown_s = 21600", "cooldown_s = 3599"),
        ("cooldown_s = 21600", "cooldown_s = 31536001"),
        ("cooldown_s = 21600", ""),
        ("cooldown_s = 21600", "cooldown_s = 21600\nurgent = true"),
        (
            "intent = \"Proposer une activité nouvelle\"",
            "intent = \"\"",
        ),
        ("intent = \"Proposer une activité nouvelle\"", &long),
    ] {
        let source = good.replacen(from, to, 1);
        assert_ne!(source, good, "remplacement sans effet : {from}");
        let accepted =
            toml::from_str::<EmotionDef>(&source).is_ok_and(|def| def.validate().is_ok());
        assert!(!accepted, "accepté à tort : {to}");
    }
}

#[test]
fn a_profile_is_calm_unless_asked_and_refuses_unknown_keys() {
    let traits = "openness = 0.5\nconscientiousness = 0.5\nextraversion = 0.5\n\
                  agreeableness = 0.5\nneuroticism = 0.5\n";
    assert_eq!(profile(traits), Personality::NEUTRAL.into());
    let full = profile(&format!("{traits}unpredictability = 0.3\nimpulses = true"));
    assert_eq!((full.unpredictability, full.impulses), (0.3, true));
    for bad in [
        "humour = 0.5",
        "unpredictability = 1.1",
        "unpredictability = nan",
    ] {
        let parsed = toml::from_str::<Profile>(&format!("{traits}{bad}"));
        assert!(!parsed.is_ok_and(|p| p.validate().is_ok()), "{bad}");
    }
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
