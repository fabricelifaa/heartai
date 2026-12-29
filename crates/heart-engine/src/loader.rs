//! Mise en cache des registres d'émotions.

use std::collections::HashMap;
use std::sync::Arc;

use heart_core::{Emotion, Registry};
use heart_plugins::{PluginHost, is_intact};
use heart_store::{PluginRecord, StoreError, StoreTx};

use crate::EngineError;

/// Émotions et registres déjà chargés. Une version publiée et une révision ne
/// changent jamais de contenu : rien n'est à invalider.
#[derive(Default)]
pub(crate) struct Loader {
    registries: HashMap<i64, Arc<Registry>>,
    emotions: HashMap<(String, String), Arc<Emotion>>,
    host: PluginHost,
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
        if !is_intact(&record) {
            return Err(corrupt().into());
        }
        let emotion = Arc::new(self.prepare(&record)?);
        self.emotions.insert(key, Arc::clone(&emotion));
        Ok(emotion)
    }

    /// Vérifie un plugin et le rend calculable.
    pub fn prepare(&mut self, record: &PluginRecord) -> Result<Emotion, EngineError> {
        Ok(self.host.prepare(record)?)
    }
}
