//! Lecture et vérification des plugins.

use std::path::Path;
use std::sync::Arc;

use heart_core::{DeltaRule, Emotion, EmotionDef, Invalid, hex};
use heart_store::PluginRecord;
use sha2::{Digest, Sha256};

use crate::PluginError;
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

pub fn builtin_plugins() -> Result<Vec<PluginRecord>, PluginError> {
    BUILTIN
        .iter()
        .map(|manifest| record(manifest, None))
        .collect()
}

/// Lit le dossier d'un plugin : `emotion.toml` et, s'il le cite, son composant.
pub fn read_folder(folder: &Path) -> Result<PluginRecord, PluginError> {
    let unreadable =
        |path: &Path, error| PluginError(format!("lecture de {} : {error}", path.display()));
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

fn checked_manifest(manifest: &str) -> Result<EmotionDef, PluginError> {
    parse_manifest(manifest).map_err(|error| PluginError(error.to_string()))
}

fn record(manifest: &str, wasm: Option<Vec<u8>>) -> Result<PluginRecord, PluginError> {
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

/// Vrai si le contenu correspond toujours à son empreinte.
pub fn is_intact(record: &PluginRecord) -> bool {
    content_hash(&record.manifest_toml, record.wasm.as_deref()) == record.sha256
}

/// Rend les plugins calculables.
#[derive(Default)]
pub struct PluginHost {
    /// Créé au premier plugin WebAssembly, pour ne pas ralentir le démarrage.
    wasm: Option<WasmHost>,
}

impl PluginHost {
    /// Vérifie un plugin et le rend calculable.
    pub fn prepare(&mut self, record: &PluginRecord) -> Result<Emotion, PluginError> {
        let def = checked_manifest(&record.manifest_toml)?;
        let rule = match &record.wasm {
            Some(bytes) => {
                let host = match &mut self.wasm {
                    Some(host) => host,
                    empty => empty.insert(WasmHost::new().map_err(PluginError)?),
                };
                let rule = host.load(bytes).map_err(PluginError)?;
                Some(Arc::new(rule) as Arc<dyn DeltaRule>)
            }
            None => None,
        };
        Ok(Emotion { def, rule })
    }
}
