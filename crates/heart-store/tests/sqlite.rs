#![allow(clippy::unwrap_used)]

use heart_core::{EmotionState, Personality};
use heart_store::{JournalKind, NewEntry, PluginRecord, SqliteStore, Store, StoreError, StoreTx};
use serde_json::json;

fn seed(id: &str) -> PluginRecord {
    PluginRecord {
        id: id.into(),
        version: "1.0.0".into(),
        manifest_toml: "api = 1".into(),
        wasm: None,
        sha256: "00".into(),
    }
}

fn open(dir: &tempfile::TempDir) -> SqliteStore {
    let seeds = [seed("fear"), seed("joy")];
    SqliteStore::open(&dir.path().join("heart.db"), &seeds, 1).unwrap()
}

fn feel_entry(summary: &str) -> NewEntry {
    NewEntry {
        kind: JournalKind::Feel,
        request: None,
        registry_revision: 1,
        payload: json!({"summary": summary, "appraisal": {"goal": 0.1}}),
        result: json!({}),
        at_ms: 5,
    }
}

fn count(dir: &tempfile::TempDir, sql: &str) -> i64 {
    rusqlite::Connection::open(dir.path().join("heart.db"))
        .unwrap()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_new_database_contains_the_seeds_at_revision_1() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.read().unwrap();
    assert_eq!(tx.revision().unwrap(), 1);
    let active: Vec<_> = tx.active_at(1).unwrap().into_keys().collect();
    assert_eq!(active, ["fear", "joy"]);
    drop(tx);
    drop(store);

    // Rouvrir ne réinstalle rien.
    let mut store = open(&dir);
    assert_eq!(store.read().unwrap().revision().unwrap(), 1);
    assert_eq!(count(&dir, "SELECT count(*) FROM plugin"), 2);
}

#[test]
fn a_database_from_the_future_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(&dir));
    let path = dir.path().join("heart.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let error = SqliteStore::open(&path, &[], 1).err().unwrap();
    assert!(matches!(error, StoreError::TooRecent(99)));
}

#[test]
fn an_uncommitted_transaction_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.write().unwrap();
    tx.insert_heart("alba", "Alba", &Personality::NEUTRAL, 1)
        .unwrap();
    drop(tx);
    assert_eq!(store.read().unwrap().heart("alba").unwrap(), None);
}

#[test]
fn deleting_a_memory_erases_its_text_from_every_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.write().unwrap();
    tx.insert_heart("alba", "Alba", &Personality::NEUTRAL, 1)
        .unwrap();
    for summary in ["Motsecret partagé", "Souvenir ordinaire"] {
        let seq = tx.append("alba", &feel_entry(summary)).unwrap();
        tx.insert_memory("alba", seq, summary, 0.5, 5).unwrap();
    }
    tx.commit().unwrap();

    let tx = store.write().unwrap();
    let found = tx.find_memories("alba", &["motsecret"]).unwrap();
    assert_eq!(found.len(), 1);
    // Un souvenir n'est accessible que depuis son propre cœur.
    assert!(!tx.delete_memory("autre", found[0].id).unwrap());
    assert!(tx.delete_memory("alba", found[0].id).unwrap());
    assert!(!tx.delete_memory("alba", found[0].id).unwrap());
    assert!(tx.find_memories("alba", &["motsecret"]).unwrap().is_empty());
    let journal = tx.journal("alba").unwrap();
    assert_eq!(journal[0].payload["summary"], json!(null));
    assert_eq!(journal[0].payload["appraisal"]["goal"], json!(0.1));
    assert_eq!(journal[1].payload["summary"], json!("Souvenir ordinaire"));
    tx.commit().unwrap();
    store.purge().unwrap();
    drop(store);

    for file in std::fs::read_dir(dir.path()).unwrap() {
        let content = std::fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&content).to_lowercase();
        assert!(!text.contains("motsecret"));
    }
}

#[test]
fn deleting_a_heart_removes_all_its_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.write().unwrap();
    tx.insert_heart("alba", "Alba", &Personality::NEUTRAL, 1)
        .unwrap();
    let state = EmotionState {
        intensity: 0.5,
        updated_ms: 5,
    };
    tx.save_state("alba", "joy", &state).unwrap();
    let seq = tx.append("alba", &feel_entry("bonjour")).unwrap();
    tx.insert_memory("alba", seq, "bonjour", 0.5, 5).unwrap();
    assert!(tx.delete_heart("alba").unwrap());
    assert!(!tx.delete_heart("alba").unwrap());
    tx.commit().unwrap();
    for table in ["heart", "emotion_state", "journal", "memory"] {
        assert_eq!(count(&dir, &format!("SELECT count(*) FROM {table}")), 0);
    }
    let matches = "SELECT count(*) FROM memory_fts WHERE memory_fts MATCH 'bonjour'";
    assert_eq!(count(&dir, matches), 0);
}

#[test]
fn search_ignores_accents_and_fts_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.write().unwrap();
    tx.insert_heart("alba", "Alba", &Personality::NEUTRAL, 1)
        .unwrap();
    let seq = tx.append("alba", &feel_entry("x")).unwrap();
    tx.insert_memory("alba", seq, "Un été à la forêt", 0.5, 5)
        .unwrap();
    let found = |words: &[&str]| tx.find_memories("alba", words).unwrap().len();
    assert_eq!(found(&["foret"]), 1);
    assert_eq!(found(&["absent", "ÉTÉ"]), 1);
    assert_eq!(found(&["absent"]), 0);
    for hostile in ["\"", "NOT", "*", "summary:x", "NEAR(a", "!!!", "^", "a\"b"] {
        assert_eq!(found(&[hostile]), 0, "{hostile}");
    }
    assert_eq!(found(&[]), 1);
}

#[test]
fn a_busy_database_is_reported_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = open(&dir);
    let mut second = open(&dir);
    let _lock = first.write().unwrap();
    assert!(matches!(second.write().err(), Some(StoreError::Busy)));
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_the_database() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let tx = store.write().unwrap();
    tx.insert_heart("alba", "Alba", &Personality::NEUTRAL, 1)
        .unwrap();
    tx.commit().unwrap();
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let mode = file.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
}
