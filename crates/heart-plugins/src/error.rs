use heart_core::Invalid;
use heart_store::StoreError;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("aucun cœur ne porte l'identifiant {0:?}")]
    HeartNotFound(String),
    #[error("un cœur porte déjà l'identifiant {0:?}")]
    HeartExists(String),
    #[error("{0}")]
    InvalidInput(#[from] Invalid),
    #[error("cette clé d'idempotence a déjà servi pour une autre demande")]
    IdempotencyConflict,
    #[error("aucun plugin ne porte l'identifiant {0:?}")]
    PluginNotFound(String),
    #[error("plugin refusé : {0}")]
    PluginRejected(String),
    #[error(
        "{id} {version} est déjà publié avec un autre contenu : \
         changez le numéro de version"
    )]
    VersionConflict { id: String, version: String },
    #[error(transparent)]
    Store(#[from] StoreError),
}
