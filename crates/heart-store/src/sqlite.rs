//! Backend SQLite : un seul fichier local, en mode WAL.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, Instant};

use heart_core::{EmotionState, Profile, Seed, States};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    Heart, JournalEntry, JournalKind, Memory, MemoryRank, NewEntry, PluginInfo, PluginRecord,
    RecordedResult, Result, Store, StoreError, StoreTx,
};

/// Migrations dans l'ordre. `PRAGMA user_version` compte celles déjà appliquées.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_surprise_et_envies.sql"),
];

const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
            _ => Self::Sqlite(error),
        }
    }
}

pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    /// Ouvre la base et la crée si besoin. Une base neuve reçoit `seeds`
    /// comme plugins ordinaires, dans la révision 1 du registre.
    pub fn open(path: &Path, seeds: &[PluginRecord], now_ms: i64) -> Result<Self> {
        create_private_file(path)?;
        let connection = Connection::open(path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        enable_wal(&connection)?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        // Un texte effacé ne doit pas rester lisible dans les pages libres.
        connection.pragma_update(None, "secure_delete", true)?;
        // Une migration peut remplacer une table citée par d'autres. Ce réglage
        // est sans effet dans une transaction : il se fait donc ici.
        connection.pragma_update(None, "foreign_keys", false)?;
        let mut store = Self { connection };
        store.migrate(seeds, now_ms)?;
        store.connection.pragma_update(None, "foreign_keys", true)?;
        Ok(store)
    }

    fn migrate(&mut self, seeds: &[PluginRecord], now_ms: i64) -> Result<()> {
        if self.schema_version()? == MIGRATIONS.len() as i64 {
            return Ok(());
        }
        let tx = self.write()?;
        // Relu sous verrou : un autre processus a pu migrer entre-temps.
        let version: i64 =
            tx.0.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let Some(pending) = usize::try_from(version)
            .ok()
            .and_then(|done| MIGRATIONS.get(done..))
        else {
            return Err(StoreError::TooRecent(version));
        };
        for migration in pending {
            tx.0.execute_batch(migration)?;
        }
        if version == 0 {
            for seed in seeds {
                tx.insert_plugin(seed, now_ms)?;
                tx.0.execute(
                    "UPDATE plugin SET active = 1 WHERE id = ?1 AND version = ?2",
                    params![seed.id, seed.version],
                )?;
            }
            tx.log_revision(now_ms)?;
        }
        tx.0.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
        tx.commit()
    }

    fn schema_version(&self) -> Result<i64> {
        Ok(self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

impl Store for SqliteStore {
    type Tx<'a> = SqliteTx<'a>;

    fn read(&mut self) -> Result<SqliteTx<'_>> {
        Ok(SqliteTx(self.connection.transaction()?))
    }

    fn write(&mut self) -> Result<SqliteTx<'_>> {
        let behavior = TransactionBehavior::Immediate;
        Ok(SqliteTx(
            self.connection.transaction_with_behavior(behavior)?,
        ))
    }

    /// Vide le fichier WAL, où un texte effacé peut subsister. Sans effet si
    /// un autre processus lit la base : le vidage aura lieu plus tard.
    fn purge(&mut self) -> Result<()> {
        self.connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

/// Crée le fichier avec des droits réservés à son propriétaire. SQLite donne
/// ensuite les mêmes droits aux fichiers `-wal` et `-shm`.
fn create_private_file(path: &Path) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Le passage en WAL peut échouer aussitôt, sans attendre `busy_timeout`,
/// quand deux processus créent la base en même temps.
fn enable_wal(connection: &Connection) -> Result<()> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match connection.pragma_update(None, "journal_mode", "WAL") {
            Ok(()) => return Ok(()),
            Err(error) => match StoreError::from(error) {
                StoreError::Busy if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                error => return Err(error),
            },
        }
    }
}

pub struct SqliteTx<'a>(Transaction<'a>);

impl SqliteTx<'_> {
    /// Enregistre la liste des plugins actifs comme nouvelle révision.
    fn log_revision(&self, now_ms: i64) -> Result<i64> {
        let mut statement = self
            .0
            .prepare_cached("SELECT id, version FROM plugin WHERE active = 1 ORDER BY id")?;
        let active = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
        self.0.execute(
            "INSERT INTO registry_log (active_json, at_ms) VALUES (?1, ?2)",
            params![to_json(&active)?, now_ms],
        )?;
        Ok(self.0.last_insert_rowid())
    }
}

impl StoreTx for SqliteTx<'_> {
    fn commit(self) -> Result<()> {
        Ok(self.0.commit()?)
    }

    fn revision(&self) -> Result<i64> {
        Ok(self
            .0
            .prepare_cached("SELECT max(revision) FROM registry_log")?
            .query_row([], |row| row.get(0))?)
    }

    fn active_at(&self, revision: i64) -> Result<BTreeMap<String, String>> {
        let json: Option<String> = self
            .0
            .prepare_cached("SELECT active_json FROM registry_log WHERE revision = ?1")?
            .query_row([revision], |row| row.get(0))
            .optional()?;
        let json =
            json.ok_or_else(|| StoreError::Corrupt(format!("révision {revision} absente")))?;
        from_json(&json, || format!("révision {revision}"))
    }

    fn plugin(&self, id: &str, version: &str) -> Result<Option<PluginRecord>> {
        Ok(self
            .0
            .prepare_cached(
                "SELECT id, version, manifest_toml, wasm, sha256 FROM plugin
                 WHERE id = ?1 AND version = ?2",
            )?
            .query_row([id, version], |row| {
                Ok(PluginRecord {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    manifest_toml: row.get(2)?,
                    wasm: row.get(3)?,
                    sha256: row.get(4)?,
                })
            })
            .optional()?)
    }

    fn plugins(&self) -> Result<Vec<PluginInfo>> {
        let mut statement = self.0.prepare_cached(
            "SELECT id, version, active, wasm IS NOT NULL, installed_ms FROM plugin
             ORDER BY id, installed_ms, version",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(PluginInfo {
                id: row.get(0)?,
                version: row.get(1)?,
                active: row.get(2)?,
                wasm: row.get(3)?,
                installed_ms: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn last_active_version(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .prepare_cached(
                "SELECT entry.value FROM registry_log, json_each(active_json) AS entry
                 WHERE entry.key = ?1 ORDER BY revision DESC LIMIT 1",
            )?
            .query_row([id], |row| row.get(0))
            .optional()?)
    }

    fn insert_plugin(&self, plugin: &PluginRecord, now_ms: i64) -> Result<()> {
        self.0.execute(
            "INSERT INTO plugin (id, version, manifest_toml, wasm, sha256, active, installed_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![
                plugin.id,
                plugin.version,
                plugin.manifest_toml,
                plugin.wasm,
                plugin.sha256,
                now_ms
            ],
        )?;
        Ok(())
    }

    fn set_active(&self, id: &str, version: Option<&str>, now_ms: i64) -> Result<i64> {
        // En deux temps, car une seule version peut être active à la fois.
        self.0
            .execute("UPDATE plugin SET active = 0 WHERE id = ?1", [id])?;
        if let Some(version) = version {
            self.0.execute(
                "UPDATE plugin SET active = 1 WHERE id = ?1 AND version = ?2",
                [id, version],
            )?;
        }
        self.log_revision(now_ms)
    }

    fn heart(&self, id: &str) -> Result<Option<Heart>> {
        self.0
            .prepare_cached(
                "SELECT id, name, profile_json, last_seq, created_ms, seed FROM heart WHERE id = ?1",
            )?
            .query_row([id], heart_row)
            .optional()?
            .transpose()
    }

    fn hearts(&self) -> Result<Vec<Heart>> {
        let mut statement = self.0.prepare_cached(
            "SELECT id, name, profile_json, last_seq, created_ms, seed FROM heart ORDER BY id",
        )?;
        let rows = statement.query_map([], heart_row)?;
        rows.map(|row| row?).collect()
    }

    fn insert_heart(
        &self,
        id: &str,
        name: &str,
        profile: &Profile,
        seed: &Seed,
        now_ms: i64,
    ) -> Result<()> {
        self.0.execute(
            "INSERT INTO heart (id, name, profile_json, created_ms, seed)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, name, to_json(profile)?, now_ms, seed.0],
        )?;
        Ok(())
    }

    fn set_profile(&self, id: &str, profile: &Profile) -> Result<()> {
        self.0.execute(
            "UPDATE heart SET profile_json = ?2 WHERE id = ?1",
            params![id, to_json(profile)?],
        )?;
        Ok(())
    }

    fn delete_heart(&self, id: &str) -> Result<bool> {
        let deleted = self.0.execute("DELETE FROM heart WHERE id = ?1", [id])?;
        self.forget_deleted_words()?;
        Ok(deleted > 0)
    }

    fn states(&self, heart_id: &str) -> Result<States> {
        let mut statement = self.0.prepare_cached(
            "SELECT emotion_id, intensity, updated_ms FROM emotion_state WHERE heart_id = ?1",
        )?;
        let rows = statement.query_map([heart_id], |row| {
            Ok((
                row.get(0)?,
                EmotionState {
                    intensity: row.get(1)?,
                    updated_ms: row.get(2)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn save_state(&self, heart_id: &str, emotion_id: &str, state: &EmotionState) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO emotion_state (heart_id, emotion_id, intensity, updated_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (heart_id, emotion_id) DO UPDATE
                 SET intensity = excluded.intensity, updated_ms = excluded.updated_ms",
            )?
            .execute(params![
                heart_id,
                emotion_id,
                state.intensity,
                state.updated_ms
            ])?;
        Ok(())
    }

    fn recorded(&self, heart_id: &str, idempotency_key: &str) -> Result<Option<RecordedResult>> {
        let row: Option<(String, String)> = self
            .0
            .prepare_cached(
                "SELECT request_sha256, result_json FROM journal
                 WHERE heart_id = ?1 AND idempotency_key = ?2",
            )?
            .query_row([heart_id, idempotency_key], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        row.map(|(request_sha256, json)| {
            Ok(RecordedResult {
                request_sha256,
                result: from_json(&json, || "résultat du journal".into())?,
            })
        })
        .transpose()
    }

    fn append(&self, heart_id: &str, entry: &NewEntry) -> Result<i64> {
        let seq = self
            .0
            .prepare_cached(
                "UPDATE heart SET last_seq = last_seq + 1 WHERE id = ?1 RETURNING last_seq",
            )?
            .query_row([heart_id], |row| row.get(0))?;
        let request = entry.request.as_ref();
        self.0
            .prepare_cached(
                "INSERT INTO journal (heart_id, seq, kind, idempotency_key, request_sha256,
                                      registry_revision, payload_json, result_json, at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?
            .execute(params![
                heart_id,
                seq,
                entry.kind.as_str(),
                request.map(|r| &r.idempotency_key),
                request.map(|r| &r.request_sha256),
                entry.registry_revision,
                to_json(&entry.payload)?,
                to_json(&entry.result)?,
                entry.at_ms
            ])?;
        Ok(seq)
    }

    fn journal(&self, heart_id: &str) -> Result<Vec<JournalEntry>> {
        let mut statement = self.0.prepare_cached(
            "SELECT seq, kind, idempotency_key, registry_revision, payload_json, result_json, at_ms
             FROM journal WHERE heart_id = ?1 ORDER BY seq",
        )?;
        let mut rows = statement.query([heart_id])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let context = || format!("entrée {seq} du journal");
            entries.push(JournalEntry {
                seq,
                kind: journal_kind(row.get_ref(1)?.as_str().ok())
                    .ok_or_else(|| StoreError::Corrupt(context()))?,
                idempotency_key: row.get(2)?,
                registry_revision: row.get(3)?,
                payload: from_json::<Value>(&row.get::<_, String>(4)?, context)?,
                result: from_json::<Value>(&row.get::<_, String>(5)?, context)?,
                at_ms: row.get(6)?,
            });
        }
        Ok(entries)
    }

    fn recent_decision(
        &self,
        heart_id: &str,
        request_sha256: &str,
        registry_revision: i64,
        since_ms: i64,
    ) -> Result<Option<Value>> {
        // La date et le résultat sont rangés après de longs textes : ils ne sont
        // lus que si besoin, et la date de temps en temps pour borner la recherche.
        const DATE_CHECK_EVERY: usize = 64;
        let mut statement = self.0.prepare_cached(
            "SELECT seq, kind, request_sha256, registry_revision
             FROM journal WHERE heart_id = ?1 ORDER BY seq DESC",
        )?;
        let mut details = self.0.prepare_cached(
            "SELECT at_ms, result_json FROM journal WHERE heart_id = ?1 AND seq = ?2",
        )?;
        let mut rows = statement.query([heart_id])?;
        let mut visited = 0;
        while let Some(row) = rows.next()? {
            visited += 1;
            match journal_kind(row.get_ref(1)?.as_str().ok()) {
                Some(JournalKind::Decide | JournalKind::Impulse) => {}
                _ => break,
            }
            let same = row.get_ref(2)?.as_str().ok() == Some(request_sha256)
                && row.get::<_, i64>(3)? == registry_revision;
            if !same && visited % DATE_CHECK_EVERY != 0 {
                continue;
            }
            let seq: i64 = row.get(0)?;
            let (at_ms, json): (i64, String) =
                details.query_row(params![heart_id, seq], |row| Ok((row.get(0)?, row.get(1)?)))?;
            if at_ms < since_ms {
                break;
            }
            if same {
                let result: Value = from_json(&json, || "résultat du journal".into())?;
                // Sinon, répéter la question prolongerait le délai sans fin.
                if result["reused"] != true {
                    return Ok(Some(result));
                }
            }
        }
        Ok(None)
    }

    fn impulses_taken(&self, heart_id: &str) -> Result<BTreeMap<String, i64>> {
        let mut statement = self.0.prepare_cached(
            "SELECT json_extract(result_json, '$.emotion') AS emotion, max(at_ms)
             FROM journal WHERE heart_id = ?1 AND kind = 'impulse' GROUP BY emotion",
        )?;
        let rows = statement.query_map([heart_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn insert_memory(
        &self,
        heart_id: &str,
        seq: i64,
        summary: &str,
        salience: f64,
        at_ms: i64,
    ) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO memory (heart_id, seq, summary, salience, at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![heart_id, seq, summary, salience, at_ms])?;
        Ok(())
    }

    fn find_memories(&self, heart_id: &str, words: &[&str]) -> Result<Vec<MemoryRank>> {
        let rank = |row: &Row<'_>| {
            Ok(MemoryRank {
                id: row.get(0)?,
                salience: row.get(1)?,
                at_ms: row.get(2)?,
            })
        };
        let ranks = if words.is_empty() {
            self.0
                .prepare_cached("SELECT id, salience, at_ms FROM memory WHERE heart_id = ?1")?
                .query_map([heart_id], rank)?
                .collect::<rusqlite::Result<_>>()?
        } else {
            self.0
                .prepare_cached(
                    "SELECT memory.id, salience, at_ms
                     FROM memory_fts JOIN memory ON memory.id = memory_fts.rowid
                     WHERE memory_fts MATCH ?2 AND heart_id = ?1",
                )?
                .query_map([heart_id, &fts_query(words)], rank)?
                .collect::<rusqlite::Result<_>>()?
        };
        Ok(ranks)
    }

    fn memory(&self, heart_id: &str, id: i64) -> Result<Option<Memory>> {
        Ok(self
            .0
            .prepare_cached(
                "SELECT id, seq, summary, salience, at_ms FROM memory
                 WHERE heart_id = ?1 AND id = ?2",
            )?
            .query_row(params![heart_id, id], |row| {
                Ok(Memory {
                    id: row.get(0)?,
                    seq: row.get(1)?,
                    summary: row.get(2)?,
                    salience: row.get(3)?,
                    at_ms: row.get(4)?,
                })
            })
            .optional()?)
    }

    fn delete_memory(&self, heart_id: &str, id: i64) -> Result<bool> {
        let seq: Option<i64> = self
            .0
            .query_row(
                "DELETE FROM memory WHERE heart_id = ?1 AND id = ?2 RETURNING seq",
                params![heart_id, id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(seq) = seq else {
            return Ok(false);
        };
        self.0.execute(
            "UPDATE journal SET payload_json = json_set(payload_json, '$.summary', NULL)
             WHERE heart_id = ?1 AND seq = ?2",
            params![heart_id, seq],
        )?;
        self.forget_deleted_words()?;
        Ok(true)
    }
}

impl SqliteTx<'_> {
    /// FTS5 garde les mots d'un texte effacé jusqu'à la prochaine fusion de
    /// son index : on la force.
    fn forget_deleted_words(&self) -> Result<()> {
        self.0.execute(
            "INSERT INTO memory_fts (memory_fts) VALUES ('optimize')",
            [],
        )?;
        Ok(())
    }
}

/// Chaque mot est mis entre guillemets : la syntaxe FTS5 qu'il pourrait
/// contenir n'est jamais interprétée.
fn fts_query(words: &[&str]) -> String {
    words
        .iter()
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn heart_row(row: &Row<'_>) -> rusqlite::Result<Result<Heart>> {
    let id: String = row.get(0)?;
    let profile: String = row.get(2)?;
    let (name, last_seq, created_ms) = (row.get(1)?, row.get(3)?, row.get(4)?);
    let seed = Seed(row.get(5)?);
    Ok(
        from_json(&profile, || format!("profil de {id}")).map(|profile| Heart {
            id,
            name,
            profile,
            last_seq,
            created_ms,
            seed,
        }),
    )
}

fn journal_kind(kind: Option<&str>) -> Option<JournalKind> {
    use JournalKind::{Created, Decide, Feel, Impulse, Profile};
    [Created, Feel, Decide, Profile, Impulse]
        .into_iter()
        .find(|known| Some(known.as_str()) == kind)
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|error| StoreError::Corrupt(error.to_string()))
}

/// L'erreur ne cite que l'emplacement, jamais le contenu : un résumé
/// d'événement ne doit pas finir dans un journal technique.
fn from_json<T: DeserializeOwned>(json: &str, context: impl Fn() -> String) -> Result<T> {
    serde_json::from_str(json).map_err(|_| StoreError::Corrupt(context()))
}
