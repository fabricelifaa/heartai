//! Lecture, vérification et mise en cache des plugins.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use heart_core::{DeltaRule, Emotion, EmotionDef, Invalid, Registry};
use heart_store::{PluginRecord, StoreError, StoreTx};
use sha2::{Digest, Sha256};

use crate::EngineError;
use crate::wasm::WasmHost;

const MANIFEST_FILE: &str = "emotion.toml";

/// Émotions livrées avec le moteur, au même format que toutes les autres.
const BUILTIN: &[&str] = &[
    include_str!("../../../emotions/anger/emotion.toml"),
    include_str!("../../../emotions/curiosity/emotion.toml"),
    include_str!("../../../emotions/fear/emotion.toml"),
    include_str!("../../../emotions/joy/emotion.toml"),
    include_str!("../../../emotions/selfishness/emotion.toml"),
];

/// Lit et vérifie un manifeste.
pub fn parse_manifest(manifest_toml: &str) -> Result<EmotionDef, Invalid> {
    let def: EmotionDef =
        toml::from_str(manifest_toml).map_err(|error| Invalid(error.to_string()))?;
    def.validate()?;
    Ok(def)
}

pub fn builtin_plugins() -> Result<Vec<PluginRecord>, EngineError> {
    BUILTIN
        .iter()
        .map(|manifest| record(manifest, None))
        .collect()
}

/// Lit le dossier d'un plugin : `emotion.toml` et, s'il le cite, son composant.
pub fn read_folder(folder: &Path) -> Result<PluginRecord, EngineError> {
    let unreadable = |path: &Path, error| {
        EngineError::PluginRejected(format!("lecture de {} : {error}", path.display()))
    };
    let path = folder.join(MANIFEST_FILE);
    let manifest = std::fs::read_to_string(&path).map_err(|error| unreadable(&path, error))?;
    let def = checked_manifest(&manifest)?;
    let wasm = def
        .wasm
        .map(|file| {
            let path = folder.join(file);
            std::fs::read(&path).map_err(|error| unreadable(&path, error))
        })
        .transpose()?;
    record(&manifest, wasm)
}

fn checked_manifest(manifest: &str) -> Result<EmotionDef, EngineError> {
    parse_manifest(manifest).map_err(|error| EngineError::PluginRejected(error.to_string()))
}

fn record(manifest: &str, wasm: Option<Vec<u8>>) -> Result<PluginRecord, EngineError> {
    // Même contenu et même empreinte, que Git ait converti les fins de ligne ou non.
    let manifest_toml = manifest.replace("\r\n", "\n");
    let def = checked_manifest(&manifest_toml)?;
    Ok(PluginRecord {
        sha256: content_hash(&manifest_toml, wasm.as_deref()),
        id: def.id,
        version: def.version,
        manifest_toml,
        wasm,
    })
}

fn content_hash(manifest_toml: &str, wasm: Option<&[u8]>) -> String {
    let mut hasher = Sha256::new();
    // La longueur sépare les deux parties sans ambiguïté.
    hasher.update((manifest_toml.len() as u64).to_le_bytes());
    hasher.update(manifest_toml);
    hasher.update(wasm.unwrap_or_default());
    hex(&hasher.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Écrire dans une chaîne ne peut pas échouer.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Émotions et registres déjà chargés. Une version publiée et une révision ne
/// changent jamais de contenu : rien n'est à invalider.
#[derive(Default)]
pub(crate) struct Loader {
    registries: HashMap<i64, Arc<Registry>>,
    emotions: HashMap<(String, String), Arc<Emotion>>,
    /// Créé au premier plugin WebAssembly, pour ne pas ralentir le démarrage.
    wasm: Option<WasmHost>,
}

impl Loader {
    /// Registre de la révision en cours dans cette transaction.
    pub fn current(&mut self, tx: &impl StoreTx) -> Result<Arc<Registry>, EngineError> {
        let revision = tx.revision()?;
        self.at(tx, revision)
    }

    pub fn at(&mut self, tx: &impl StoreTx, revision: i64) -> Result<Arc<Registry>, EngineError> {
        if let Some(registry) = self.registries.get(&revision) {
            return Ok(Arc::clone(registry));
        }
        let mut emotions = Vec::new();
        for (id, version) in tx.active_at(revision)? {
            emotions.push(self.emotion(tx, id, version)?);
        }
        let registry = Arc::new(Registry::new(revision, emotions));
        self.registries.insert(revision, Arc::clone(&registry));
        Ok(registry)
    }

    fn emotion(
        &mut self,
        tx: &impl StoreTx,
        id: String,
        version: String,
    ) -> Result<Arc<Emotion>, EngineError> {
        let key = (id, version);
        if let Some(emotion) = self.emotions.get(&key) {
            return Ok(Arc::clone(emotion));
        }
        let corrupt = || StoreError::Corrupt(format!("plugin {} {}", key.0, key.1));
        let record = tx.plugin(&key.0, &key.1)?.ok_or_else(corrupt)?;
        if content_hash(&record.manifest_toml, record.wasm.as_deref()) != record.sha256 {
            return Err(corrupt().into());
        }
        let emotion = Arc::new(self.prepare(&record)?);
        self.emotions.insert(key, Arc::clone(&emotion));
        Ok(emotion)
    }

    /// Vérifie un plugin et le rend calculable.
    pub fn prepare(&mut self, record: &PluginRecord) -> Result<Emotion, EngineError> {
        let def = checked_manifest(&record.manifest_toml)?;
        let rule = match &record.wasm {
            Some(bytes) => {
                let host = match &mut self.wasm {
                    Some(host) => host,
                    empty => empty.insert(WasmHost::new().map_err(EngineError::PluginRejected)?),
                };
                let rule = host.load(bytes).map_err(EngineError::PluginRejected)?;
                Some(Arc::new(rule) as Arc<dyn DeltaRule>)
            }
            None => None,
        };
        Ok(Emotion { def, rule })
    }
}
