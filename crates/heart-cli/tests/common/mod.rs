//! Base temporaire, commande `heartai` et vrai client MCP pour les tests.

#![allow(clippy::unwrap_used, dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use rmcp::model::{CallToolRequestParams, CallToolResult, ProtocolVersion};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientLifecycleMode, ClientServiceExt, RoleClient};
use serde_json::{Value, json};
use tempfile::TempDir;

pub type Client = RunningService<RoleClient, ()>;

pub struct Home {
    dir: TempDir,
}

pub fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

pub fn legacy() -> ClientLifecycleMode {
    ClientLifecycleMode::Initialize
}

pub fn modern() -> ClientLifecycleMode {
    ClientLifecycleMode::Discover {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
    }
}

impl Home {
    pub fn empty() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// Base contenant Alba et Rex, sans surprise pour que les valeurs soient
    /// celles du cahier des charges.
    pub fn new() -> Self {
        Self::with_settings("unpredictability = 0.0")
    }

    /// Alba et Rex avec ces réglages à la place de ceux de leur profil d'exemple.
    pub fn with_settings(settings: &str) -> Self {
        let home = Self::empty();
        for (id, name, profile) in [
            ("alba", "Alba", "companion"),
            ("rex", "Rex", "game-character"),
        ] {
            let source = repo(&format!("examples/profiles/{profile}.toml"));
            let source = std::fs::read_to_string(source).unwrap();
            let traits = source
                .lines()
                .filter(|l| !l.starts_with("unpredictability"));
            let text = traits.chain([settings]).collect::<Vec<_>>().join("\n");
            let path = home.path("profil-de-test.toml");
            std::fs::write(&path, text).unwrap();
            let profile = path.to_str().unwrap();
            home.ok(&["heart", "create", id, "--name", name, "--profile", profile]);
        }
        home
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_heartai"));
        command
            .env("HEARTAI_DB", self.path("heart.db"))
            .env_remove("HEARTAI_HEART");
        command
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    /// Lance une commande qui doit réussir et renvoie sa sortie.
    #[track_caller]
    pub fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?} : {error}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Lance une commande qui doit échouer et renvoie son erreur.
    #[track_caller]
    pub fn fails(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(!output.status.success(), "{args:?} aurait dû échouer");
        String::from_utf8(output.stderr).unwrap()
    }

    pub async fn connect(&self, mode: ClientLifecycleMode) -> Client {
        self.connect_with(mode, &[], Stdio::null()).await
    }

    pub async fn connect_with(
        &self,
        mode: ClientLifecycleMode,
        envs: &[(&str, &str)],
        stderr: Stdio,
    ) -> Client {
        self.connect_args(mode, &[], envs, stderr).await
    }

    /// Lance `heartai serve` avec ces arguments et s'y connecte.
    pub async fn connect_args(
        &self,
        mode: ClientLifecycleMode,
        args: &[&str],
        envs: &[(&str, &str)],
        stderr: Stdio,
    ) -> Client {
        let mut command = self.command();
        command.arg("serve").args(args).envs(envs.iter().copied());
        let (process, _) = TokioChildProcess::builder(tokio::process::Command::from(command))
            .stderr(stderr)
            .spawn()
            .unwrap();
        ().serve_with_lifecycle(process, mode).await.unwrap()
    }
}

pub async fn call(client: &Client, tool: &'static str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("les arguments doivent être un objet");
    };
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
        .await
        .unwrap()
}

/// Appel qui doit réussir : renvoie `structuredContent`.
#[track_caller]
pub fn content(result: CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{result:?}");
    result.structured_content.unwrap()
}

/// Appel qui doit échouer : renvoie le code d'erreur.
#[track_caller]
pub fn error_code(result: CallToolResult) -> String {
    assert_eq!(result.is_error, Some(true), "{result:?}");
    assert_eq!(result.structured_content, None);
    let text = &result.content[0].as_text().unwrap().text;
    let error: Value = serde_json::from_str(text).unwrap();
    error["code"].as_str().unwrap().into()
}

pub fn feel(heart: &str, key: &str, summary: &str, appraisal: Value) -> Value {
    json!({
        "heart_id": heart,
        "idempotency_key": key,
        "summary": summary,
        "appraisal": appraisal,
    })
}

/// Exemple `heart_decide` de la section 6 du cahier des charges.
pub fn share_or_keep(heart: &str) -> Value {
    json!({
        "heart_id": heart,
        "idempotency_key": "tour-42-choix",
        "question": "Partager la récompense avec mon partenaire ?",
        "options": [
            { "id": "partager", "label": "Partager",
              "features": { "self_gain": 0.3, "other_gain": 0.8, "fairness": 0.6, "effort": 0.1 } },
            { "id": "garder", "label": "Tout garder",
              "features": { "self_gain": 0.9, "other_gain": -0.4, "fairness": -0.5, "risk": 0.1 } }
        ]
    })
}

#[track_caller]
pub fn close(actual: &Value, expected: f64) {
    let actual = actual.as_f64().unwrap();
    assert!((actual - expected).abs() <= 1e-4, "{actual} ≠ {expected}");
}
