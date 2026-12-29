//! API HTTP locale : le cœur simulé pour un jeu ou une application, avec ou
//! sans modèle d'IA.

mod body;

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, ORIGIN};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use heart_engine::{Catalog, Engine, EngineError, Invalid, RecallResult, now_ms};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower_http::cors::CorsLayer;

use body::{DecideBody, FeelBody, RecallQuery};

const DEFAULT_RECALL_LIMIT: usize = 5;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MIN_TOKEN_CHARS: usize = 16;

/// Réglages de l'API.
pub struct Settings {
    /// Jeton attendu dans l'en-tête `Authorization: Bearer …`.
    pub token: String,
    pub catalog: Catalog,
    /// Pages web autorisées à appeler l'API. Vide : aucune.
    pub allowed_origins: Vec<String>,
}

/// Sert l'API sur cette adresse. `ready` reçoit l'adresse réelle, utile quand
/// le port demandé est 0.
pub async fn serve(
    engine: Engine,
    address: SocketAddr,
    settings: Settings,
    ready: impl FnOnce(SocketAddr),
) -> Result<(), Box<dyn Error>> {
    if address.ip() != Ipv4Addr::LOCALHOST {
        return Err("l'API HTTP n'écoute que sur 127.0.0.1".into());
    }
    let router = router(engine, settings)?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("écoute sur {address} : {error}"))?;
    ready(listener.local_addr()?);
    Ok(axum::serve(listener, router).await?)
}

#[derive(Clone)]
struct App {
    engine: Arc<Mutex<Engine>>,
    catalog: Arc<Catalog>,
}

fn router(engine: Engine, settings: Settings) -> Result<Router, Box<dyn Error>> {
    if settings.token.chars().count() < MIN_TOKEN_CHARS {
        return Err(format!("le jeton doit faire au moins {MIN_TOKEN_CHARS} caractères").into());
    }
    let origins = settings
        .allowed_origins
        .iter()
        .map(|origin| HeaderValue::from_str(origin))
        .collect::<Result<Vec<_>, _>>()?;
    let app = App {
        engine: Arc::new(Mutex::new(engine)),
        catalog: Arc::new(settings.catalog),
    };
    let cors = CorsLayer::new()
        .allow_origin(origins.clone())
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([AUTHORIZATION, CONTENT_TYPE]);
    // Seule l'empreinte du jeton est gardée et comparée : la durée de la
    // comparaison n'apprend rien sur le jeton.
    let token: Arc<[u8]> = Sha256::digest(settings.token).to_vec().into();
    // La dernière couche ajoutée s'exécute en premier.
    Ok(Router::new()
        .route("/v1/hearts/{id}/feel", post(feel))
        .route("/v1/hearts/{id}/decide", post(decide))
        .route("/v1/hearts/{id}/state", get(state))
        .route("/v1/hearts/{id}/memories", get(memories))
        .route("/v1/hearts/{id}/impulse", post(impulse))
        .fallback(async || ApiError::new(StatusCode::NOT_FOUND, "NOT_FOUND", "route inconnue"))
        .method_not_allowed_fallback(async || {
            let status = StatusCode::METHOD_NOT_ALLOWED;
            ApiError::new(status, "METHOD_NOT_ALLOWED", "méthode refusée")
        })
        .with_state(app)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(from_fn_with_state(token, check_token))
        .layer(cors)
        .layer(from_fn_with_state(Arc::from(origins), check_origin)))
}

/// Erreur renvoyée en JSON avec un code stable.
struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    fn internal(cause: impl std::fmt::Display) -> Self {
        // Les erreurs du stockage citent un emplacement, jamais un contenu.
        tracing::error!(%cause, "erreur interne");
        let status = StatusCode::INTERNAL_SERVER_ERROR;
        Self::new(status, "INTERNAL", "erreur interne du moteur")
    }
}

impl From<EngineError> for ApiError {
    fn from(error: EngineError) -> Self {
        let status = match error.code() {
            "HEART_NOT_FOUND" => StatusCode::NOT_FOUND,
            "INVALID_INPUT" => StatusCode::BAD_REQUEST,
            "IDEMPOTENCY_CONFLICT" => StatusCode::CONFLICT,
            "STORE_BUSY" => StatusCode::SERVICE_UNAVAILABLE,
            _ => return Self::internal(error),
        };
        Self::new(status, error.code(), error.to_string())
    }
}

impl From<Invalid> for ApiError {
    fn from(error: Invalid) -> Self {
        EngineError::from(error).into()
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Invalid(rejection.body_text()).into()
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Invalid(rejection.body_text()).into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        // Le message peut citer la demande : seul le code est journalisé.
        tracing::info!(code = self.code, "appel refusé");
        let body = json!({ "code": self.code, "message": self.message });
        (self.status, Json(body)).into_response()
    }
}

/// Une page web ouverte dans un navigateur ne doit pas pouvoir piloter le cœur.
async fn check_origin(
    State(allowed): State<Arc<[HeaderValue]>>,
    request: Request,
    next: Next,
) -> Response {
    let mut origins = request.headers().get_all(ORIGIN).iter();
    if origins.all(|origin| allowed.contains(origin)) {
        next.run(request).await
    } else {
        let status = StatusCode::FORBIDDEN;
        ApiError::new(status, "ORIGIN_NOT_ALLOWED", "origine non autorisée").into_response()
    }
}

async fn check_token(State(expected): State<Arc<[u8]>>, request: Request, next: Next) -> Response {
    let given = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| Sha256::digest(token));
    if given.is_some_and(|digest| digest[..] == expected[..]) {
        next.run(request).await
    } else {
        let status = StatusCode::UNAUTHORIZED;
        ApiError::new(status, "UNAUTHORIZED", "jeton absent ou incorrect").into_response()
    }
}

type Reply = Result<Json<Value>, ApiError>;

impl App {
    /// SQLite est synchrone : le calcul quitte les fils asynchrones.
    async fn run<T, F>(&self, operation: F) -> Reply
    where
        T: Serialize,
        F: FnOnce(&mut Engine) -> Result<T, EngineError> + Send + 'static,
    {
        let engine = Arc::clone(&self.engine);
        let work = move || {
            // Une panique annule sa transaction : le moteur reste utilisable.
            let mut engine = engine.lock().unwrap_or_else(PoisonError::into_inner);
            let result = operation(&mut engine)?;
            serde_json::to_value(result).map_err(ApiError::internal)
        };
        tokio::task::spawn_blocking(work)
            .await
            .map_err(ApiError::internal)?
            .map(Json)
    }
}

async fn state(State(app): State<App>, Path(heart): Path<String>) -> Reply {
    app.run(move |engine| engine.state(&heart, now_ms())).await
}

async fn feel(
    State(app): State<App>,
    Path(heart): Path<String>,
    body: Result<Json<FeelBody>, JsonRejection>,
) -> Reply {
    let (key, request) = body?.0.into_request(&app.catalog)?;
    app.run(move |engine| {
        let result = engine.feel(&heart, &key, &request, now_ms())?;
        for warning in &result.warnings {
            tracing::warn!(emotion = warning.emotion, "plugin en échec");
        }
        Ok(result)
    })
    .await
}

async fn decide(
    State(app): State<App>,
    Path(heart): Path<String>,
    body: Result<Json<DecideBody>, JsonRejection>,
) -> Reply {
    let (key, request) = body?.0.into_request(&app.catalog)?;
    app.run(move |engine| engine.decide(&heart, &key, &request, now_ms()))
        .await
}

async fn memories(
    State(app): State<App>,
    Path(heart): Path<String>,
    query: Result<Query<RecallQuery>, QueryRejection>,
) -> Reply {
    let RecallQuery { query, limit } = query?.0;
    let limit = limit.unwrap_or(DEFAULT_RECALL_LIMIT);
    app.run(move |engine| {
        let memories = engine.recall(&heart, query.as_deref(), limit, now_ms())?;
        Ok(RecallResult::from(memories))
    })
    .await
}

async fn impulse(State(app): State<App>, Path(heart): Path<String>) -> Reply {
    app.run(move |engine| {
        let impulse = engine.impulse(&heart, now_ms())?;
        Ok(json!({ "impulse": impulse }))
    })
    .await
}
