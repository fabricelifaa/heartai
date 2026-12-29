use heart_core::Invalid;
use heart_plugins::PluginError;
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
    #[error(transparent)]
    PluginRejected(#[from] PluginError),
    #[error(
        "{id} {version} est déjà publié avec un autre contenu : \
         changez le numéro de version"
    )]
    VersionConflict { id: String, version: String },
    #[error("hasard du système indisponible : {0}")]
    Random(getrandom::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl EngineError {
    /// Code stable, commun à MCP et à HTTP. Le message d'une erreur
    /// `INTERNAL` est réservé aux journaux techniques.
    pub fn code(&self) -> &'static str {
        match self {
            Self::HeartNotFound(_) => "HEART_NOT_FOUND",
            Self::InvalidInput(_) => "INVALID_INPUT",
            Self::IdempotencyConflict => "IDEMPOTENCY_CONFLICT",
            Self::Store(StoreError::Busy) => "STORE_BUSY",
            _ => "INTERNAL",
        }
    }
}
