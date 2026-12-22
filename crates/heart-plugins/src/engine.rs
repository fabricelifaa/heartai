//! Opérations du moteur. Chacune tient dans une seule transaction.

use std::collections::BTreeMap;
use std::path::Path;

use heart_core::{
    Appraisal, Candidate, Change, Decision, Invalid, MEMORY_THRESHOLD, Mood, Personality, States,
    Warning, decide, feel, mood, recall_score,
};
use heart_store::{
    Heart, JournalEntry, JournalKind, Memory, NewEntry, PluginInfo, PluginRecord, RequestKey,
    SqliteStore, Store, StoreError, StoreTx,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::EngineError;
use crate::loader::{Loader, builtin_plugins, hex};

const MAX_TEXT_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 100;
const MAX_ID_CHARS: usize = 64;
const MAX_KEY_CHARS: usize = 200;
const OPTION_COUNT: std::ops::RangeInclusive<usize> = 2..=8;
const RECALL_LIMIT: std::ops::RangeInclusive<usize> = 1..=20;

type Result<T, E = EngineError> = std::result::Result<T, E>;

/// Événement à appliquer à un cœur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeelRequest {
    pub summary: String,
    pub appraisal: Appraisal,
    /// Crée un souvenir même si l'événement a peu d'effet.
    pub remember: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FeelResult {
    /// Intensité de chaque émotion avant et après l'événement.
    pub emotions: BTreeMap<String, Change>,
    /// Plus forte variation d'intensité, en valeur absolue.
    pub salience: f64,
    pub memory_created: bool,
    /// Plugins en échec, dont l'effet a été compté comme nul.
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DecideRequest {
    pub question: String,
    pub options: Vec<Candidate>,
}

/// Effet d'une commande sur le registre des plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub id: String,
    pub version: String,
    pub revision: i64,
    /// Faux si le plugin était déjà dans l'état demandé.
    pub changed: bool,
}

/// Toutes les données d'un cœur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Export {
    pub heart: Heart,
    pub state: States,
    pub journal: Vec<JournalEntry>,
    pub memories: Vec<Memory>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    pub entries: usize,
    /// Écarts entre les valeurs recalculées et les valeurs enregistrées.
    pub gaps: Vec<String>,
}

pub struct Engine<S = SqliteStore> {
    store: S,
    loader: Loader,
}

impl Engine {
    /// Ouvre la base locale et la crée si besoin, avec les émotions de départ.
    pub fn open(path: &Path, now_ms: i64) -> Result<Self> {
        let store = SqliteStore::open(path, &builtin_plugins()?, now_ms)?;
        Ok(Self::new(store))
    }
}

impl<S: Store> Engine<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            loader: Loader::default(),
        }
    }

    // --- Outils du modèle ---

    pub fn state(&mut self, heart_id: &str, now_ms: i64) -> Result<Mood> {
        let tx = self.store.read()?;
        let heart = require_heart(&tx, heart_id)?;
        let registry = self.loader.current(&tx)?;
        let states = tx.states(heart_id)?;
        Ok(mood(&registry, &heart.personality, &states, now_ms))
    }

    pub fn feel(
        &mut self,
        heart_id: &str,
        idempotency_key: &str,
        request: &FeelRequest,
        now_ms: i64,
    ) -> Result<FeelResult> {
        check_text("summary", &request.summary, MAX_TEXT_CHARS)?;
        request.appraisal.validate()?;
        let key = request_key(JournalKind::Feel, idempotency_key, request)?;

        let tx = self.store.write()?;
        let heart = require_heart(&tx, heart_id)?;
        if let Some(result) = already_done(&tx, heart_id, &key)? {
            return Ok(result);
        }
        let registry = self.loader.current(&tx)?;
        let outcome = feel(
            &registry,
            &heart.personality,
            &tx.states(heart_id)?,
            &request.appraisal,
            now_ms,
        );
        let result = FeelResult {
            memory_created: request.remember || outcome.salience >= MEMORY_THRESHOLD,
            salience: outcome.salience,
            emotions: outcome.changes,
            warnings: outcome.warnings,
        };
        for id in result.emotions.keys() {
            if let Some(state) = outcome.states.get(id) {
                tx.save_state(heart_id, id, state)?;
            }
        }
        let seq = tx.append(
            heart_id,
            &NewEntry {
                kind: JournalKind::Feel,
                request: Some(key),
                registry_revision: registry.revision(),
                payload: to_value(request)?,
                result: to_value(&result)?,
                at_ms: now_ms,
            },
        )?;
        if result.memory_created {
            tx.insert_memory(heart_id, seq, &request.summary, result.salience, now_ms)?;
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn decide(
        &mut self,
        heart_id: &str,
        idempotency_key: &str,
        request: &DecideRequest,
        now_ms: i64,
    ) -> Result<Decision> {
        check_text("question", &request.question, MAX_TEXT_CHARS)?;
        check_options(&request.options)?;
        let key = request_key(JournalKind::Decide, idempotency_key, request)?;

        let tx = self.store.write()?;
        let heart = require_heart(&tx, heart_id)?;
        if let Some(result) = already_done(&tx, heart_id, &key)? {
            return Ok(result);
        }
        let registry = self.loader.current(&tx)?;
        let states = tx.states(heart_id)?;
        let decision = decide(
            &registry,
            &heart.personality,
            &states,
            &request.options,
            now_ms,
        );
        tx.append(
            heart_id,
            &NewEntry {
                kind: JournalKind::Decide,
                request: Some(key),
                registry_revision: registry.revision(),
                payload: to_value(request)?,
                result: to_value(&decision)?,
                at_ms: now_ms,
            },
        )?;
        tx.commit()?;
        Ok(decision)
    }

    /// Souvenirs les plus marquants, affaiblis par leur âge.
    pub fn recall(
        &mut self,
        heart_id: &str,
        query: Option<&str>,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<Memory>> {
        if !RECALL_LIMIT.contains(&limit) {
            return Err(invalid(format!(
                "limit doit être compris entre {} et {} (reçu : {limit})",
                RECALL_LIMIT.start(),
                RECALL_LIMIT.end()
            )));
        }
        let query = query.unwrap_or_default();
        if query.chars().count() > MAX_TEXT_CHARS {
            return Err(invalid(format!(
                "query fait {MAX_TEXT_CHARS} caractères au maximum"
            )));
        }
        let words: Vec<&str> = query
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|word| !word.is_empty())
            .collect();

        let tx = self.store.read()?;
        require_heart(&tx, heart_id)?;
        let mut ranks: Vec<_> = tx
            .find_memories(heart_id, &words)?
            .into_iter()
            .map(|m| {
                (
                    recall_score(m.salience, now_ms.saturating_sub(m.at_ms)),
                    m.id,
                )
            })
            .collect();
        // À score égal, le souvenir le plus récent passe devant.
        ranks.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut memories = Vec::new();
        for (_, id) in ranks.into_iter().take(limit) {
            memories.extend(tx.memory(heart_id, id)?);
        }
        Ok(memories)
    }

    // --- Administration des cœurs ---

    pub fn create_heart(
        &mut self,
        id: &str,
        name: &str,
        personality: &Personality,
        now_ms: i64,
    ) -> Result<()> {
        check_heart_id(id)?;
        check_text("name", name, MAX_LABEL_CHARS)?;
        personality.validate()?;
        let tx = self.store.write()?;
        if tx.heart(id)?.is_some() {
            return Err(EngineError::HeartExists(id.into()));
        }
        tx.insert_heart(id, name, personality, now_ms)?;
        let payload = json!({ "name": name, "personality": personality });
        append_admin(&tx, id, JournalKind::Created, payload, now_ms)?;
        Ok(tx.commit()?)
    }

    pub fn set_personality(
        &mut self,
        id: &str,
        personality: &Personality,
        now_ms: i64,
    ) -> Result<()> {
        personality.validate()?;
        let tx = self.store.write()?;
        require_heart(&tx, id)?;
        tx.set_personality(id, personality)?;
        let payload = json!({ "personality": personality });
        append_admin(&tx, id, JournalKind::Profile, payload, now_ms)?;
        Ok(tx.commit()?)
    }

    pub fn hearts(&mut self) -> Result<Vec<Heart>> {
        Ok(self.store.read()?.hearts()?)
    }

    pub fn heart(&mut self, id: &str) -> Result<Heart> {
        require_heart(&self.store.read()?, id)
    }

    pub fn delete_heart(&mut self, id: &str) -> Result<()> {
        let tx = self.store.write()?;
        if !tx.delete_heart(id)? {
            return Err(EngineError::HeartNotFound(id.into()));
        }
        tx.commit()?;
        Ok(self.store.purge()?)
    }

    /// Souvenirs d'un cœur, du plus ancien au plus récent.
    pub fn memories(&mut self, heart_id: &str) -> Result<Vec<Memory>> {
        let tx = self.store.read()?;
        require_heart(&tx, heart_id)?;
        all_memories(&tx, heart_id)
    }

    /// Efface un souvenir. Renvoie faux s'il n'existe pas.
    pub fn delete_memory(&mut self, heart_id: &str, memory_id: i64) -> Result<bool> {
        let tx = self.store.write()?;
        require_heart(&tx, heart_id)?;
        let deleted = tx.delete_memory(heart_id, memory_id)?;
        tx.commit()?;
        self.store.purge()?;
        Ok(deleted)
    }

    pub fn export(&mut self, heart_id: &str) -> Result<Export> {
        let tx = self.store.read()?;
        Ok(Export {
            heart: require_heart(&tx, heart_id)?,
            state: tx.states(heart_id)?,
            journal: tx.journal(heart_id)?,
            memories: all_memories(&tx, heart_id)?,
        })
    }

    /// Recalcule tout le journal et compare avec ce qui est enregistré.
    pub fn replay(&mut self, heart_id: &str) -> Result<ReplayReport> {
        let tx = self.store.read()?;
        let heart = require_heart(&tx, heart_id)?;
        let journal = tx.journal(heart_id)?;
        let mut gaps = Vec::new();
        let mut personality = Personality::NEUTRAL;
        let mut states = States::new();

        for (expected_seq, entry) in (1..).zip(&journal) {
            let seq = entry.seq;
            if seq != expected_seq {
                gaps.push(format!("entrée {expected_seq} absente du journal"));
                break;
            }
            match entry.kind {
                JournalKind::Created | JournalKind::Profile => {
                    personality = field(entry, &entry.payload, "personality")?;
                }
                JournalKind::Feel => {
                    let registry = self.loader.at(&tx, entry.registry_revision)?;
                    let appraisal: Appraisal = field(entry, &entry.payload, "appraisal")?;
                    let outcome = feel(&registry, &personality, &states, &appraisal, entry.at_ms);
                    let recorded: BTreeMap<String, Change> =
                        field(entry, &entry.result, "emotions")?;
                    if outcome.changes != recorded {
                        gaps.push(format!("entrée {seq} : intensités différentes"));
                    }
                    states = outcome.states;
                }
                JournalKind::Decide => {
                    let registry = self.loader.at(&tx, entry.registry_revision)?;
                    let options: Vec<Candidate> = field(entry, &entry.payload, "options")?;
                    let decision = decide(&registry, &personality, &states, &options, entry.at_ms);
                    let recorded: Decision = from_value(entry, entry.result.clone())?;
                    if decision != recorded {
                        gaps.push(format!("entrée {seq} : décision différente"));
                    }
                }
            }
        }

        if journal.last().map_or(0, |entry| entry.seq) != heart.last_seq {
            gaps.push("la fin du journal est absente".into());
        }
        if personality != heart.personality {
            gaps.push("personnalité différente de celle du journal".into());
        }
        let stored = tx.states(heart_id)?;
        let ids: std::collections::BTreeSet<_> = states.keys().chain(stored.keys()).collect();
        for id in ids {
            let (replayed, stored) = (states.get(id), stored.get(id));
            if replayed != stored {
                gaps.push(format!(
                    "état de {id} : recalculé {}, enregistré {}",
                    describe_state(replayed),
                    describe_state(stored)
                ));
            }
        }
        Ok(ReplayReport {
            entries: journal.len(),
            gaps,
        })
    }

    // --- Administration des plugins ---

    /// Vérifie, enregistre et active un plugin. Une nouvelle version remplace
    /// l'ancienne et garde l'état.
    pub fn add_plugin(&mut self, plugin: &PluginRecord, now_ms: i64) -> Result<Applied> {
        self.loader.prepare(plugin)?;
        let tx = self.store.write()?;
        match tx.plugin(&plugin.id, &plugin.version)? {
            Some(known) if known.sha256 != plugin.sha256 => {
                return Err(EngineError::VersionConflict {
                    id: plugin.id.clone(),
                    version: plugin.version.clone(),
                });
            }
            Some(_) => {}
            None => tx.insert_plugin(plugin, now_ms)?,
        }
        activate(tx, &plugin.id, plugin.version.clone(), true, now_ms)
    }

    /// Rebranche la dernière version active d'un plugin.
    pub fn enable_plugin(&mut self, id: &str, now_ms: i64) -> Result<Applied> {
        self.switch_plugin(id, true, now_ms)
    }

    /// Débranche un plugin. Son dernier état est gardé.
    pub fn disable_plugin(&mut self, id: &str, now_ms: i64) -> Result<Applied> {
        self.switch_plugin(id, false, now_ms)
    }

    fn switch_plugin(&mut self, id: &str, enable: bool, now_ms: i64) -> Result<Applied> {
        let tx = self.store.write()?;
        let version = tx
            .last_active_version(id)?
            .ok_or_else(|| EngineError::PluginNotFound(id.into()))?;
        activate(tx, id, version, enable, now_ms)
    }

    pub fn plugins(&mut self) -> Result<Vec<PluginInfo>> {
        Ok(self.store.read()?.plugins()?)
    }
}

fn activate(
    tx: impl StoreTx,
    id: &str,
    version: String,
    enable: bool,
    now_ms: i64,
) -> Result<Applied> {
    let mut revision = tx.revision()?;
    let wanted = enable.then_some(version.as_str());
    let changed = tx.active_at(revision)?.get(id).map(String::as_str) != wanted;
    if changed {
        revision = tx.set_active(id, wanted, now_ms)?;
        tx.commit()?;
    }
    Ok(Applied {
        id: id.into(),
        version,
        revision,
        changed,
    })
}

fn require_heart(tx: &impl StoreTx, id: &str) -> Result<Heart> {
    tx.heart(id)?
        .ok_or_else(|| EngineError::HeartNotFound(id.into()))
}

fn append_admin(
    tx: &impl StoreTx,
    heart_id: &str,
    kind: JournalKind,
    payload: Value,
    now_ms: i64,
) -> Result<()> {
    let entry = NewEntry {
        kind,
        request: None,
        registry_revision: tx.revision()?,
        payload,
        result: json!({}),
        at_ms: now_ms,
    };
    tx.append(heart_id, &entry)?;
    Ok(())
}

fn all_memories(tx: &impl StoreTx, heart_id: &str) -> Result<Vec<Memory>> {
    let mut ids: Vec<i64> = tx
        .find_memories(heart_id, &[])?
        .into_iter()
        .map(|memory| memory.id)
        .collect();
    ids.sort_unstable();
    let mut memories = Vec::new();
    for id in ids {
        memories.extend(tx.memory(heart_id, id)?);
    }
    Ok(memories)
}

/// Résultat enregistré si cette demande a déjà été traitée.
fn already_done<T: DeserializeOwned>(
    tx: &impl StoreTx,
    heart_id: &str,
    key: &RequestKey,
) -> Result<Option<T>> {
    let Some(recorded) = tx.recorded(heart_id, &key.idempotency_key)? else {
        return Ok(None);
    };
    if recorded.request_sha256 != key.request_sha256 {
        return Err(EngineError::IdempotencyConflict);
    }
    serde_json::from_value(recorded.result)
        .map(Some)
        .map_err(|_| StoreError::Corrupt("résultat du journal".into()).into())
}

/// L'empreinte couvre le type de demande : une même clé ne peut pas servir à
/// la fois à un événement et à une décision.
fn request_key<T: Serialize>(
    kind: JournalKind,
    idempotency_key: &str,
    request: &T,
) -> Result<RequestKey> {
    check_text("idempotency_key", idempotency_key, MAX_KEY_CHARS)?;
    // Les champs d'une structure sont toujours écrits dans le même ordre.
    let canonical = serde_json::to_string(&(kind, request))
        .map_err(|error| StoreError::Corrupt(error.to_string()))?;
    Ok(RequestKey {
        idempotency_key: idempotency_key.into(),
        request_sha256: hex(&Sha256::digest(canonical)),
    })
}

fn describe_state(state: Option<&heart_core::EmotionState>) -> String {
    state.map_or_else(
        || "absent".into(),
        |state| format!("{} à {} ms", state.intensity, state.updated_ms),
    )
}

fn field<T: DeserializeOwned>(entry: &JournalEntry, value: &Value, name: &str) -> Result<T> {
    from_value(entry, value.get(name).cloned().unwrap_or_default())
}

fn from_value<T: DeserializeOwned>(entry: &JournalEntry, value: Value) -> Result<T> {
    serde_json::from_value(value)
        .map_err(|_| StoreError::Corrupt(format!("entrée {} du journal", entry.seq)).into())
}

fn to_value<T: Serialize>(value: &T) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| StoreError::Corrupt(error.to_string()).into())
}

fn invalid(message: String) -> EngineError {
    Invalid(message).into()
}

fn check_text(name: &str, text: &str, max: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > max {
        return Err(invalid(format!(
            "{name} doit faire de 1 à {max} caractères"
        )));
    }
    Ok(())
}

fn check_heart_id(id: &str) -> Result<()> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    if id.is_empty() || id.len() > MAX_ID_CHARS || !id.bytes().all(allowed) {
        return Err(invalid(format!(
            "l'identifiant d'un cœur fait de 1 à {MAX_ID_CHARS} lettres sans accent, \
             chiffres, tirets ou soulignés"
        )));
    }
    Ok(())
}

fn check_options(options: &[Candidate]) -> Result<()> {
    if !OPTION_COUNT.contains(&options.len()) {
        return Err(invalid(format!(
            "options doit contenir de {} à {} options (reçu : {})",
            OPTION_COUNT.start(),
            OPTION_COUNT.end(),
            options.len()
        )));
    }
    let mut seen = std::collections::HashSet::new();
    for option in options {
        check_text("id d'option", &option.id, MAX_ID_CHARS)?;
        check_text("label", &option.label, MAX_LABEL_CHARS)?;
        option
            .features
            .validate()
            .map_err(|error| invalid(format!("option {:?} : {error}", option.id)))?;
        if !seen.insert(&option.id) {
            return Err(invalid(format!("option {:?} en double", option.id)));
        }
    }
    Ok(())
}

/// Heure du système, en millisecondes depuis 1970.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}
