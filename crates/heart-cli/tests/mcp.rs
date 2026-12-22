//! Le vrai binaire, piloté par un vrai client MCP.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "../../heart-plugins/tests/support/mod.rs"]
mod support;

use std::process::Stdio;

use common::{Home, call, close, content, error_code, feel, legacy, modern, repo, share_or_keep};
use serde_json::{Value, json};

#[tokio::test]
async fn test_1_passes_with_both_protocol_versions() {
    for (mode, version) in [(legacy(), "2025-11-25"), (modern(), "2026-07-28")] {
        let home = Home::new();
        let client = home.connect(mode).await;
        let negotiated = client.peer_info().unwrap().protocol_version.to_string();
        assert_eq!(negotiated, version);

        let tools = client.list_all_tools().await.unwrap();
        let names: Vec<_> = tools.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(
            names,
            ["heart_state", "heart_feel", "heart_decide", "heart_recall"]
        );
        for tool in &tools {
            let read_only = matches!(tool.name.as_ref(), "heart_state" | "heart_recall");
            let annotations = tool.annotations.as_ref().unwrap();
            assert_eq!(annotations.read_only_hint, Some(read_only));
            assert!(tool.output_schema.is_some());
            let required = tool.input_schema["required"].as_array().unwrap();
            assert!(required.contains(&json!("heart_id")));
        }

        for (heart, share, keep, choice) in [
            ("alba", 1.0854, -0.2470, "partager"),
            ("rex", 0.5144, 0.8219, "garder"),
        ] {
            let result = content(call(&client, "heart_decide", share_or_keep(heart)).await);
            assert_eq!(result["recommendation"], choice);
            close(&result["scores"][0]["score"], share);
            close(&result["scores"][1]["score"], keep);
        }

        let threat = json!({ "goal": -0.4, "threat": 0.9 });
        let arguments = feel("alba", "e1", "Une ombre suit Alba", threat);
        let result = content(call(&client, "heart_feel", arguments).await);
        close(&result["emotions"]["fear"]["after"], 0.7254);
        assert_eq!(result["memory_created"], true);

        let state = content(call(&client, "heart_state", json!({ "heart_id": "alba" })).await);
        assert_eq!(state["dominant"][0], "fear");
        assert_eq!(state["emotions"].as_array().unwrap().len(), 5);

        let query = json!({ "heart_id": "alba", "query": "ombre" });
        let recall = content(call(&client, "heart_recall", query).await);
        assert_eq!(recall["memories"][0]["summary"], "Une ombre suit Alba");
        assert!(
            recall["memories"][0]["date"]
                .as_str()
                .unwrap()
                .ends_with('Z')
        );
        client.cancel().await.unwrap();
    }
}

#[tokio::test]
async fn the_default_heart_makes_heart_id_optional() {
    let home = Home::new();
    let client = home
        .connect_with(modern(), &[("HEARTAI_HEART", "rex")], Stdio::null())
        .await;
    let tools = client.list_all_tools().await.unwrap();
    let required = tools[0].input_schema.get("required");
    assert!(required.is_none_or(|list| !list.as_array().unwrap().contains(&json!("heart_id"))));
    let base = |state: &Value| state["emotions"][0]["baseline"].as_f64().unwrap();
    let rex = content(call(&client, "heart_state", json!({})).await);
    close(&json!(base(&rex)), 0.14);
    // Un identifiant explicite reste prioritaire.
    let alba = content(call(&client, "heart_state", json!({ "heart_id": "alba" })).await);
    close(&json!(base(&alba)), 0.0);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn business_errors_have_a_stable_code() {
    let home = Home::new();
    let client = home.connect(legacy()).await;
    let code = async |tool, arguments| error_code(call(&client, tool, arguments).await);
    assert_eq!(
        code("heart_state", json!({ "heart_id": "zoe" })).await,
        "HEART_NOT_FOUND"
    );
    let good = feel("alba", "k", "Bonjour", json!({ "goal": 0.5 }));
    for (tool, arguments) in [
        ("heart_state", json!({})),
        (
            "heart_feel",
            feel("alba", "k", "x", json!({ "threat": -0.5 })),
        ),
        ("heart_feel", feel("alba", "k", "x", json!({ "peur": 0.5 }))),
        ("heart_feel", feel("alba", "k", "", json!({}))),
        ("heart_feel", json!({ "heart_id": "alba" })),
        ("heart_recall", json!({ "heart_id": "alba", "limit": 21 })),
    ] {
        assert_eq!(code(tool, arguments).await, "INVALID_INPUT");
    }
    content(call(&client, "heart_feel", good).await);
    let other = feel("alba", "k", "Autre", json!({ "goal": 0.5 }));
    assert_eq!(code("heart_feel", other).await, "IDEMPOTENCY_CONFLICT");

    let mut database = rusqlite::Connection::open(home.path("heart.db")).unwrap();
    let lock = database
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let blocked = feel("alba", "k2", "Bonjour", json!({}));
    assert_eq!(code("heart_feel", blocked.clone()).await, "STORE_BUSY");
    drop(lock);
    content(call(&client, "heart_feel", blocked).await);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn test_3_a_plugin_is_seen_without_restarting_the_server() {
    let home = Home::new();
    let client = home.connect(modern()).await;
    let sadness = async || {
        let state = content(call(&client, "heart_state", json!({ "heart_id": "alba" })).await);
        let emotions = state["emotions"].as_array().unwrap().clone();
        emotions.into_iter().find(|e| e["id"] == "sadness")
    };
    assert_eq!(sadness().await, None);

    let folder = repo("examples/emotions/sadness");
    home.ok(&["plugin", "add", folder.to_str().unwrap()]);
    close(&sadness().await.unwrap()["intensity"], 0.0600);
    let setback = feel("alba", "e", "Le projet échoue", json!({ "goal": -0.8 }));
    let result = content(call(&client, "heart_feel", setback).await);
    close(&result["emotions"]["sadness"]["after"], 0.4661);

    home.ok(&["plugin", "disable", "sadness"]);
    assert_eq!(sadness().await, None);
    let decision = content(call(&client, "heart_decide", share_or_keep("alba")).await);
    let contributions = &decision["scores"][0]["contributions"];
    assert_eq!(contributions.get("sadness"), None);

    home.ok(&["plugin", "enable", "sadness"]);
    // L'état gardé reprend : quelques secondes d'oubli seulement.
    let resumed = sadness().await.unwrap()["intensity"].as_f64().unwrap();
    assert!(resumed > 0.45 && resumed <= 0.4662, "{resumed}");
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn hostile_plugins_leave_the_server_running() {
    let home = Home::new();
    let client = home.connect(modern()).await;
    let folder = home.path("plugin");
    std::fs::create_dir(&folder).unwrap();
    for (id, body) in [
        ("looping", support::INFINITE_LOOP),
        ("greedy", support::TOO_MUCH_MEMORY),
        ("nan", &support::returns("(f64.const nan)")),
    ] {
        support::write_plugin(&folder, id, &support::component(body));
        home.ok(&["plugin", "add", folder.to_str().unwrap()]);
    }
    support::write_plugin(&folder, "spy", &support::component_with_import());
    let refusal = home.fails(&["plugin", "add", folder.to_str().unwrap()]);
    assert!(refusal.contains("import interdit"), "{refusal}");

    for key in ["a", "b"] {
        let event = feel("alba", key, "Bonne nouvelle", json!({ "goal": 0.8 }));
        let result = content(call(&client, "heart_feel", event).await);
        let warned: Vec<_> = result["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|warning| warning["emotion"].as_str().unwrap())
            .collect();
        assert_eq!(warned, ["greedy", "looping", "nan"]);
        let joy = &result["emotions"]["joy"];
        assert!(joy["after"].as_f64() > joy["before"].as_f64());
    }
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn technical_logs_never_contain_an_event() {
    let home = Home::new();
    let log = home.path("log.txt");
    let file = std::fs::File::create(&log).unwrap();
    let client = home
        .connect_with(modern(), &[("RUST_LOG", "trace")], file.into())
        .await;
    let secret = "Motsecret";
    for (key, appraisal) in [
        ("a", json!({ "threat": 0.9 })),
        ("b", json!({ "threat": 9 })),
    ] {
        call(&client, "heart_feel", feel("alba", key, secret, appraisal)).await;
    }
    let query = json!({ "heart_id": "alba", "query": secret });
    call(&client, "heart_recall", query).await;
    client.cancel().await.unwrap();
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains("INVALID_INPUT"), "journal vide : {text:?}");
    assert!(!text.contains(secret));
}
