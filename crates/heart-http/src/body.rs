//! Demandes HTTP. Un mot du catalogue peut remplacer les notes.

use heart_engine::{
    Appraisal, Candidate, Catalog, DecideRequest, Features, FeelRequest, Invalid, Stakes,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeelBody {
    idempotency_key: String,
    /// Mot du catalogue, à la place de `appraisal`.
    event: Option<String>,
    appraisal: Option<Appraisal>,
    /// Les faits. Par défaut, le mot du catalogue.
    summary: Option<String>,
    #[serde(default)]
    remember: bool,
}

impl FeelBody {
    pub fn into_request(self, catalog: &Catalog) -> Result<(String, FeelRequest), Invalid> {
        let appraisal = match (&self.event, self.appraisal) {
            (Some(word), None) => catalog.event(word)?,
            (None, Some(appraisal)) => appraisal,
            _ => return Err(Invalid("donnez soit event, soit appraisal".into())),
        };
        let request = FeelRequest {
            summary: self
                .summary
                .or(self.event)
                .ok_or_else(|| Invalid("summary est obligatoire sans event".into()))?,
            appraisal,
            remember: self.remember,
        };
        Ok((self.idempotency_key, request))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecideBody {
    idempotency_key: String,
    question: String,
    options: Vec<OptionBody>,
    #[serde(default)]
    stakes: Stakes,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionBody {
    /// Par défaut, le mot du catalogue.
    id: Option<String>,
    /// Par défaut, l'identifiant.
    label: Option<String>,
    /// Mot du catalogue, à la place de `features`.
    action: Option<String>,
    features: Option<Features>,
    #[serde(default)]
    blocked: bool,
}

impl OptionBody {
    fn into_candidate(self, catalog: &Catalog) -> Result<Candidate, Invalid> {
        let features = match (&self.action, self.features) {
            (Some(word), None) => catalog.action(word)?,
            (None, Some(features)) => features,
            _ => {
                let message = "chaque option doit donner soit action, soit features";
                return Err(Invalid(message.into()));
            }
        };
        let id = self
            .id
            .or(self.action)
            .ok_or_else(|| Invalid("id d'option est obligatoire sans action".into()))?;
        Ok(Candidate {
            label: self.label.unwrap_or_else(|| id.clone()),
            id,
            features,
            blocked: self.blocked,
        })
    }
}

impl DecideBody {
    pub fn into_request(self, catalog: &Catalog) -> Result<(String, DecideRequest), Invalid> {
        let request = DecideRequest {
            question: self.question,
            options: self
                .options
                .into_iter()
                .map(|option| option.into_candidate(catalog))
                .collect::<Result<_, _>>()?,
            stakes: self.stakes,
        };
        Ok((self.idempotency_key, request))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecallQuery {
    pub query: Option<String>,
    pub limit: Option<usize>,
}
