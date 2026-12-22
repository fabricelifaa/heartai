//! Plusieurs processus sur la même base, et arrêts brutaux.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::process::Stdio;
use std::time::Duration;

use common::{Client, Home, call, content, feel, modern};
use serde_json::json;

const EVENTS: usize = 500;

async fn send_events(client: Client, name: &str) {
    for i in 0..EVENTS {
        let appraisal = json!({ "goal": (i as f64 * 0.7).sin(), "threat": 0.1 });
        let event = feel("alba", &format!("{name}-{i}"), "événement", appraisal);
        let first = content(call(&client, "heart_feel", event.clone()).await);
        if i % 10 == 0 {
            // Un client qui répète sa demande ne la fait pas compter deux fois.
            assert_eq!(content(call(&client, "heart_feel", event).await), first);
        }
    }
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn two_processes_lose_and_duplicate_nothing() {
    let home = Home::new();
    let first = home.connect(modern()).await;
    let second = home.connect(modern()).await;
    tokio::join!(send_events(first, "a"), send_events(second, "b"));
    let export: serde_json::Value = serde_json::from_str(&home.ok(&["export", "alba"])).unwrap();
    // L'entrée 1 est la création du cœur.
    assert_eq!(export["heart"]["last_seq"], 2 * EVENTS + 1);
    assert_eq!(export["journal"].as_array().unwrap().len(), 2 * EVENTS + 1);
    assert!(home.ok(&["replay", "alba"]).contains("aucun écart"));
}

#[test]
fn processes_can_create_the_same_database_together() {
    let home = Home::empty();
    let children: Vec<_> = (0..8)
        .map(|_| {
            home.command()
                .args(["plugin", "list"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{error}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).lines().count(), 5);
    }
}

#[test]
fn a_killed_server_never_leaves_a_state_without_its_journal() {
    let home = Home::new();
    let mut last_seq = 1;
    for round in 0..6 {
        let mut server = home
            .command()
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = server.stdin.take().unwrap();
        let initialize = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": "test", "version": "1" } } });
        writeln!(input, "{initialize}").unwrap();
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        writeln!(input, "{ready}").unwrap();
        // L'écriture se fait à part : elle bloque quand le tube est plein.
        let writer = std::thread::spawn(move || {
            for i in 0..20_000 {
                let arguments = feel("alba", &format!("{round}-{i}"), "x", json!({ "goal": 0.2 }));
                let request = json!({ "jsonrpc": "2.0", "id": i + 1, "method": "tools/call",
                    "params": { "name": "heart_feel", "arguments": arguments } });
                if writeln!(input, "{request}").is_err() {
                    break;
                }
            }
        });
        std::thread::sleep(Duration::from_millis(300 + 37 * round));
        server.kill().unwrap();
        server.wait().unwrap();
        writer.join().unwrap();

        let report = home.ok(&["replay", "alba"]);
        assert!(report.contains("aucun écart"), "{report}");
        let seq: u64 = report.split(' ').next().unwrap().parse().unwrap();
        assert!(seq > last_seq, "aucun événement traité avant l'arrêt");
        last_seq = seq;
    }
}
