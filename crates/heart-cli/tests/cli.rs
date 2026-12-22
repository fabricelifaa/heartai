//! Commandes d'administration.

#![allow(clippy::unwrap_used)]

mod common;

use common::{Home, call, content, feel, modern, repo};
use serde_json::{Value, json};

#[test]
fn hearts_are_managed_from_the_command_line() {
    let home = Home::new();
    let list = home.ok(&["heart", "list"]);
    assert_eq!(list.lines().count(), 2);
    let show = home.ok(&["heart", "show", "rex"]);
    assert!(show.contains("Rex (rex)") && show.contains("Égoïsme"));

    let profile = repo("examples/profiles/agent.toml");
    let profile = profile.to_str().unwrap();
    let duplicate = [
        "heart",
        "create",
        "rex",
        "--name",
        "R",
        "--profile",
        profile,
    ];
    assert!(home.fails(&duplicate).contains("déjà"));
    let bad_id = [
        "heart",
        "create",
        "a b",
        "--name",
        "R",
        "--profile",
        profile,
    ];
    assert!(home.fails(&bad_id).contains("identifiant"));

    home.ok(&["heart", "set-profile", "rex", profile]);
    assert!(
        home.ok(&["heart", "show", "rex"])
            .contains("agreeableness        0.50")
    );
    assert!(home.ok(&["replay", "rex"]).contains("2 entrées"));

    home.ok(&["heart", "delete", "rex"]);
    assert!(home.fails(&["heart", "show", "rex"]).contains("aucun cœur"));
    assert!(
        home.fails(&["heart", "delete", "rex"])
            .contains("aucun cœur")
    );
}

#[test]
fn an_incomplete_or_invalid_profile_is_refused() {
    let home = Home::empty();
    let good = std::fs::read_to_string(repo("examples/profiles/agent.toml")).unwrap();
    let path = home.path("profil.toml");
    for bad in [
        good.replace("openness = 0.5", "openness = 1.5"),
        good.replace("openness = 0.5", ""),
        format!("{good}\nhumour = 0.5"),
    ] {
        std::fs::write(&path, bad).unwrap();
        let profile = path.to_str().unwrap();
        let args = ["heart", "create", "x", "--name", "X", "--profile", profile];
        home.fails(&args);
    }
    assert_eq!(home.ok(&["heart", "list"]), "");
}

#[test]
fn the_starting_emotions_are_ordinary_plugins() {
    let home = Home::empty();
    home.ok(&["plugin", "disable", "fear"]);
    assert!(home.ok(&["plugin", "disable", "fear"]).contains("déjà"));
    let list = home.ok(&["plugin", "list"]);
    let fear = list.lines().find(|line| line.starts_with("fear")).unwrap();
    assert!(fear.ends_with("débranché"));
    let folder = repo("emotions/fear");
    assert!(
        home.ok(&["plugin", "add", folder.to_str().unwrap()])
            .contains("branché")
    );
    assert!(
        home.fails(&["plugin", "enable", "inconnu"])
            .contains("inconnu")
    );
    assert!(
        home.fails(&["plugin", "add", "absent"])
            .contains("emotion.toml")
    );
}

#[tokio::test]
async fn memories_can_be_listed_erased_and_exported() {
    let home = Home::new();
    let client = home.connect(modern()).await;
    let event = feel("alba", "e", "Un orage terrible", json!({ "threat": 0.9 }));
    content(call(&client, "heart_feel", event).await);

    let list = home.ok(&["memory", "list", "alba"]);
    assert!(list.contains("Un orage terrible"));
    let number = list.split_whitespace().next().unwrap();
    home.fails(&["memory", "delete", "rex", number]);
    // L'effacement marche aussi pendant que le serveur tourne.
    home.ok(&["memory", "delete", "alba", number]);
    home.fails(&["memory", "delete", "alba", number]);
    client.cancel().await.unwrap();

    let text = home.ok(&["export", "alba"]);
    assert!(!text.contains("orage"));
    let export: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(export["journal"].as_array().unwrap().len(), 2);
    assert_eq!(export["memories"], json!([]));
    assert_eq!(export["heart"]["name"], "Alba");
    assert!(export["state"]["fear"]["intensity"].as_f64().unwrap() > 0.5);
    assert!(home.ok(&["replay", "alba"]).contains("aucun écart"));
}

#[test]
fn replay_reports_a_gap_and_fails() {
    let home = Home::new();
    rusqlite::Connection::open(home.path("heart.db"))
        .unwrap()
        .execute(
            "INSERT INTO emotion_state VALUES ('alba', 'joy', 0.9, 1)",
            [],
        )
        .unwrap();
    let output = home.run(&["replay", "alba"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stdout).unwrap().contains("joy"));
}
