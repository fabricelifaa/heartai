//! Stockage des cœurs : plugins, états, journal et souvenirs.
//!
//! Le trait [`Store`] isole le reste du projet de SQLite, pour qu'un second
//! backend puisse être ajouté sans toucher à `heart-core`.

mod sqlite;

use std::collections::BTreeMap;

use heart_core::{EmotionState, Profile, Seed, States};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use sqlite::{SqliteStore, SqliteTx};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("la base est occupée par un autre processus")]
    Busy,
    #[error("cette base vient d'une version plus récente de heartai (schéma {0})")]
    TooRecent(i64),
    #[error("donnée illisible dans la base : {0}")]
    Corrupt(String),
    #[error("erreur SQLite : {0}")]
    Sqlite(rusqlite::Error),
    #[error("accès au fichier de base impossible : {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Heart {
    pub id: String,
    pub name: String,
    pub profile: Profile,
    pub last_seq: i64,
    pub created_ms: i64,
    /// Absente des exports : elle permet de prévoir les choix du cœur.
    #[serde(skip)]
    pub seed: Seed,
}

/// Version publiée d'un plugin. Son contenu ne change jamais.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRecord {
    pub id: String,
    pub version: String,
    pub manifest_toml: String,
    pub wasm: Option<Vec<u8>>,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub active: bool,
    pub wasm: bool,
    pub installed_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalKind {
    Created,
    Feel,
    Decide,
    Profile,
    Impulse,
}

impl JournalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Feel => "feel",
            Self::Decide => "decide",
            Self::Profile => "profile",
            Self::Impulse => "impulse",
        }
    }
}

/// Identifie une demande pour ne l'appliquer qu'une fois.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestKey {
    pub idempotency_key: String,
    pub request_sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewEntry {
    pub kind: JournalKind,
    pub request: Option<RequestKey>,
    pub registry_revision: i64,
    pub payload: Value,
    pub result: Value,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JournalEntry {
    pub seq: i64,
    pub kind: JournalKind,
    pub idempotency_key: Option<String>,
    pub registry_revision: i64,
    pub payload: Value,
    pub result: Value,
    pub at_ms: i64,
}

/// Résultat déjà enregistré pour une clé d'idempotence.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedResult {
    pub request_sha256: String,
    pub result: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Memory {
    pub id: i64,
    pub seq: i64,
    pub summary: String,
    pub salience: f64,
    pub at_ms: i64,
}

/// De quoi classer un souvenir sans lire son texte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryRank {
    pub id: i64,
    pub salience: f64,
    pub at_ms: i64,
}

/// Base de données capable d'ouvrir des transactions.
pub trait Store {
    type Tx<'a>: StoreTx
    where
        Self: 'a;

    /// Transaction de lecture : vue cohérente, sans bloquer les écrivains.
    fn read(&mut self) -> Result<Self::Tx<'_>>;

    /// Transaction d'écriture, réservée dès l'ouverture pour que l'état lu
    /// soit encore à jour au moment de l'enregistrement.
    fn write(&mut self) -> Result<Self::Tx<'_>>;

    /// Retire des fichiers de travail les textes déjà effacés de la base.
    fn purge(&mut self) -> Result<()>;
}

/// Opérations d'une transaction. Sans [`StoreTx::commit`], tout est annulé.
pub trait StoreTx {
    fn commit(self) -> Result<()>;

    // Registre des plugins
    fn revision(&self) -> Result<i64>;
    /// Plugins actifs à une révision : identifiant et version.
    fn active_at(&self, revision: i64) -> Result<BTreeMap<String, String>>;
    fn plugin(&self, id: &str, version: &str) -> Result<Option<PluginRecord>>;
    fn plugins(&self) -> Result<Vec<PluginInfo>>;
    /// Dernière version active d'un plugin, même s'il est débranché.
    fn last_active_version(&self, id: &str) -> Result<Option<String>>;
    fn insert_plugin(&self, plugin: &PluginRecord, now_ms: i64) -> Result<()>;
    /// Active une version, ou débranche le plugin avec `None`. Crée une
    /// nouvelle révision du registre et la renvoie.
    fn set_active(&self, id: &str, version: Option<&str>, now_ms: i64) -> Result<i64>;

    // Cœurs
    fn heart(&self, id: &str) -> Result<Option<Heart>>;
    fn hearts(&self) -> Result<Vec<Heart>>;
    fn insert_heart(
        &self,
        id: &str,
        name: &str,
        profile: &Profile,
        seed: &Seed,
        now_ms: i64,
    ) -> Result<()>;
    fn set_profile(&self, id: &str, profile: &Profile) -> Result<()>;
    /// Supprime le cœur et toutes ses données.
    fn delete_heart(&self, id: &str) -> Result<bool>;

    // États
    fn states(&self, heart_id: &str) -> Result<States>;
    fn save_state(&self, heart_id: &str, emotion_id: &str, state: &EmotionState) -> Result<()>;

    // Journal
    fn recorded(&self, heart_id: &str, idempotency_key: &str) -> Result<Option<RecordedResult>>;
    /// Ajoute une entrée et renvoie son numéro.
    fn append(&self, heart_id: &str, entry: &NewEntry) -> Result<i64>;
    fn journal(&self, heart_id: &str) -> Result<Vec<JournalEntry>>;
    /// Résultat d'une décision identique prise depuis `since_ms`. Une décision
    /// antérieure au dernier événement, au dernier changement de profil ou à la
    /// révision en cours ne compte pas, ni une décision elle-même réutilisée.
    fn recent_decision(
        &self,
        heart_id: &str,
        request_sha256: &str,
        registry_revision: i64,
        since_ms: i64,
    ) -> Result<Option<Value>>;
    /// Date de la dernière envie prise pour chaque émotion.
    fn impulses_taken(&self, heart_id: &str) -> Result<BTreeMap<String, i64>>;

    // Souvenirs
    fn insert_memory(
        &self,
        heart_id: &str,
        seq: i64,
        summary: &str,
        salience: f64,
        at_ms: i64,
    ) -> Result<()>;
    /// Souvenirs contenant au moins un des mots, ou tous si `words` est vide.
    fn find_memories(&self, heart_id: &str, words: &[&str]) -> Result<Vec<MemoryRank>>;
    fn memory(&self, heart_id: &str, id: i64) -> Result<Option<Memory>>;
    /// Efface un souvenir et son texte dans le journal.
    fn delete_memory(&self, heart_id: &str, id: i64) -> Result<bool>;
}
