//! L'API HTTP du vrai binaire, sans modèle d'IA.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::Duration;

use common::{Home, call, close, content, feel, modern, repo, share_or_keep};
use serde_json::{Value, json};

const TOKEN: &str = "jeton-de-test-0123456789";

struct Server {
    /// Absent quand le processus appartient au client MCP.
    process: Option<Child>,
    address: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

/// Adresse annoncée par le serveur sur sa sortie d'erreur.
fn address_in(log: &str) -> Option<String> {
    let (_, rest) = log.split_once("http://")?;
    Some(rest.split_once("/v1")?.0.to_owned())
}

impl Server {
    fn start(home: &Home, args: &[&str]) -> Self {
        let mut process = home
            .command()
            .args(["serve", "--http", "127.0.0.1:0"])
            .args(args)
            .env("HEARTAI_HTTP_TOKEN", TOKEN)
            // Sans client MCP : l'entrée est vide et le serveur reste actif.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut errors = BufReader::new(process.stderr.take().unwrap());
        let mut line = String::new();
        errors.read_line(&mut line).unwrap();
        // Le tube doit rester lu, sinon un journal pourrait bloquer le serveur.
        std::thread::spawn(move || std::io::copy(&mut errors, &mut std::io::sink()));
        Self {
            process: Some(process),
            address: address_in(&line).expect(&line),
        }
    }

    /// Envoie une requête et renvoie le statut, les en-têtes et le corps.
    fn send(&self, method: &str, path: &str, headers: &[&str], body: &str) -> (u16, String, Value) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n",
            self.address,
            body.len()
        );
        for header in headers {
            request += &format!("{header}\r\n");
        }
        write!(stream, "{request}\r\n{body}").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        let json = serde_json::from_str(body).unwrap_or(Value::Null);
        (status, head.to_lowercase(), json)
    }

    fn call(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let authorization = format!("Authorization: Bearer {TOKEN}");
        let (status, _, json) = self.send(method, path, &[&authorization], body);
        (status, json)
    }

    #[track_caller]
    fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, json) = self.call(method, path, &body.to_string());
        assert_eq!(status, 200, "{json}");
        json
    }
}

fn share_or_keep_in_words(key: &str) -> Value {
    json!({
        "idempotency_key": key,
        "question": "Partager la récompense avec mon partenaire ?",
        "options": [{ "action": "share" }, { "id": "garder", "action": "keep" }],
    })
}

#[tokio::test]
async fn test_1_gives_the_same_decision_by_http_and_by_mcp() {
    let home = Home::new();
    let server = Server::start(&home, &[]);
    // Le serveur MCP est un autre processus, sur la même base.
    let client = home.connect(modern()).await;
    for (heart, share, keep, choice) in [
        ("alba", 1.0854, -0.2470, "partager"),
        ("rex", 0.5144, 0.8219, "garder"),
    ] {
        let by_mcp = content(call(&client, "heart_decide", share_or_keep(heart)).await);
        let mut body = share_or_keep(heart);
        body.as_object_mut().unwrap().remove("heart_id");
        body["idempotency_key"] = json!("http");
        body["question"] = json!("La même chose par HTTP ?");
        let path = format!("/v1/hearts/{heart}/decide");
        let by_http = server.ok("POST", &path, body);
        assert_eq!(by_http, by_mcp);
        assert_eq!(by_http["recommendation"], choice);
        close(&by_http["scores"][0]["score"], share);
        close(&by_http["scores"][1]["score"], keep);

        let in_words = server.ok("POST", &path, share_or_keep_in_words("mots"));
        assert_eq!(in_words["scores"][0]["id"], "share");
        assert_eq!(
            in_words["scores"][0]["score"],
            by_http["scores"][0]["score"]
        );
        assert_eq!(
            in_words["scores"][1]["score"],
            by_http["scores"][1]["score"]
        );
    }
    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn one_process_serves_mcp_and_http_together() {
    let home = Home::new();
    let log = home.path("log.txt");
    let client = home
        .connect_args(
            modern(),
            &["--http", "127.0.0.1:0"],
            &[("HEARTAI_HTTP_TOKEN", TOKEN)],
            std::fs::File::create(&log).unwrap().into(),
        )
        .await;
    let mut address = None;
    for _ in 0..100 {
        address = address_in(&std::fs::read_to_string(&log).unwrap());
        if address.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let server = Server {
        process: None,
        address: address.expect("API non annoncée"),
    };

    // Un événement envoyé par le jeu est aussitôt vu par le modèle, et inversement.
    let danger = json!({ "idempotency_key": "jeu", "event": "danger" });
    server.ok("POST", "/v1/hearts/rex/feel", danger);
    let state = content(call(&client, "heart_state", json!({ "heart_id": "rex" })).await);
    assert_eq!(state["dominant"][0], "fear");
    let event = feel("rex", "modèle", "Un trésor", json!({ "goal": 0.9 }));
    content(call(&client, "heart_feel", event).await);
    let memories = server.ok("GET", "/v1/hearts/rex/memories?query=tresor", json!(""));
    assert_eq!(memories["memories"][0]["summary"], "Un trésor");

    // Le client MCP parti, le processus ne garde pas le port.
    client.cancel().await.unwrap();
    assert!(TcpStream::connect(&server.address).is_err());
}

#[test]
fn the_process_stops_by_itself_when_its_mcp_client_leaves() {
    let home = Home::new();
    let mut process = home
        .command()
        .args(["serve", "--http", "127.0.0.1:0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = process.stdin.take().unwrap();
    let initialize = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" } } });
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    writeln!(input, "{initialize}\n{ready}").unwrap();
    let mut answer = String::new();
    let mut output = BufReader::new(process.stdout.take().unwrap());
    output.read_line(&mut answer).unwrap();
    // La sortie standard ne contient que du MCP.
    assert_eq!(serde_json::from_str::<Value>(&answer).unwrap()["id"], 0);
    drop(input);
    for _ in 0..100 {
        if let Some(status) = process.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    process.kill().unwrap();
    panic!("le processus tourne encore");
}

#[test]
fn a_heart_feels_remembers_and_gets_bored_without_a_model() {
    let home = Home::with_settings("impulses = true");
    let boredom = repo("examples/emotions/boredom");
    home.ok(&["plugin", "add", boredom.to_str().unwrap()]);
    let server = Server::start(&home, &[]);
    let boredom = |mood: &Value| {
        let emotions = mood["emotions"].as_array().unwrap();
        emotions.iter().find(|e| e["id"] == "boredom").unwrap()["intensity"].clone()
    };
    close(
        &boredom(&server.ok("GET", "/v1/hearts/alba/state", json!(""))),
        0.82,
    );

    // Au repos, l'ennui dépasse déjà son seuil.
    let first = server.ok("POST", "/v1/hearts/alba/impulse", json!({}));
    assert_eq!(first["impulse"]["emotion"], "boredom");
    let second = server.ok("POST", "/v1/hearts/alba/impulse", json!({}));
    assert_eq!(second, json!({ "impulse": null }));

    let event = json!({ "idempotency_key": "e1", "event": "discovery" });
    let felt = server.ok("POST", "/v1/hearts/alba/feel", event.clone());
    close(&felt["emotions"]["boredom"]["after"], 0.0738);
    assert_eq!(server.ok("POST", "/v1/hearts/alba/feel", event), felt);
    let event = json!({ "idempotency_key": "e2", "summary": "Un été en forêt",
                        "appraisal": { "goal": 0.9 } });
    server.ok("POST", "/v1/hearts/alba/feel", event);

    let path = "/v1/hearts/alba/memories?limit=5&query=for%C3%AAt";
    let found = server.ok("GET", path, json!(""));
    assert_eq!(found["memories"].as_array().unwrap().len(), 1);
    assert_eq!(found["memories"][0]["summary"], "Un été en forêt");
    let all = server.ok("GET", "/v1/hearts/alba/memories", json!(""));
    assert_eq!(all["memories"].as_array().unwrap().len(), 2);
    drop(server);
    assert!(home.ok(&["replay", "alba"]).contains("aucun écart"));
}

#[test]
fn only_authorized_callers_are_served() {
    let home = Home::new();
    let server = Server::start(&home, &["--allow-origin", "http://localhost:3000"]);
    let path = "/v1/hearts/alba/state";
    let good = format!("Authorization: Bearer {TOKEN}");
    let code = |headers: &[&str]| {
        let (status, _, json) = server.send("GET", path, headers, "");
        (status, json["code"].as_str().unwrap_or_default().to_owned())
    };
    assert_eq!(code(&[&good]), (200, String::new()));
    for headers in [
        &[][..],
        &["Authorization: Bearer mauvais"],
        &["Authorization: Bearer "],
        &[&format!("Authorization: Basic {TOKEN}")],
    ] {
        assert_eq!(code(headers), (401, "UNAUTHORIZED".into()), "{headers:?}");
    }
    for origin in ["https://exemple.fr", "null", "http://localhost:3001"] {
        let origin = format!("Origin: {origin}");
        let refused = (403, "ORIGIN_NOT_ALLOWED".into());
        assert_eq!(code(&[&good, &origin]), refused, "{origin}");
    }

    let origin = "Origin: http://localhost:3000";
    let (status, head, _) = server.send("GET", path, &[&good, origin], "");
    assert_eq!(status, 200);
    let allowed = "access-control-allow-origin: http://localhost:3000";
    assert!(head.contains(allowed), "{head}");
    // Demande préalable du navigateur, qui n'envoie jamais le jeton.
    let preflight = [
        origin,
        "Access-Control-Request-Method: POST",
        "Access-Control-Request-Headers: authorization,content-type",
    ];
    let (status, head, _) = server.send("OPTIONS", path, &preflight, "");
    assert_eq!(status, 200);
    assert!(
        head.contains(allowed) && head.contains("authorization"),
        "{head}"
    );
}

#[test]
fn http_errors_have_a_stable_code() {
    let home = Home::new();
    let server = Server::start(&home, &[]);
    let code = |method, path: &str, body: Value| {
        let (status, json) = server.call(method, path, &body.to_string());
        (status, json["code"].as_str().unwrap().to_owned())
    };
    let feel = "/v1/hearts/alba/feel";
    let decide = "/v1/hearts/alba/decide";
    let invalid = (400, "INVALID_INPUT".to_owned());
    for body in [
        json!({}),
        json!({ "idempotency_key": "k" }),
        json!({ "idempotency_key": "k", "event": "inconnu" }),
        json!({ "idempotency_key": "k", "event": "gift", "appraisal": {} }),
        json!({ "idempotency_key": "k", "appraisal": { "goal": 0.5 } }),
        json!({ "idempotency_key": "k", "summary": "x", "appraisal": { "threat": -1 } }),
        json!({ "idempotency_key": "k", "event": "gift", "autre": 1 }),
    ] {
        assert_eq!(code("POST", feel, body.clone()), invalid, "{body}");
    }
    let mut request = share_or_keep_in_words("k");
    request["options"][0] = json!({ "id": "x" });
    assert_eq!(code("POST", decide, request), invalid);
    let path = "/v1/hearts/alba/memories?limit=21";
    assert_eq!(code("GET", path, json!("")), invalid);
    assert_eq!(server.call("POST", feel, "{").0, 400);
    assert_eq!(server.call("POST", feel, &" ".repeat(70_000)).0, 400);

    let gift = json!({ "idempotency_key": "k", "event": "gift" });
    let missing = code("POST", "/v1/hearts/zoe/feel", gift.clone());
    assert_eq!(missing, (404, "HEART_NOT_FOUND".into()));
    server.ok("POST", feel, gift);
    let other = json!({ "idempotency_key": "k", "event": "danger" });
    let conflict = (409, "IDEMPOTENCY_CONFLICT".into());
    assert_eq!(code("POST", feel, other), conflict);
    assert_eq!(code("GET", "/autre", json!("")), (404, "NOT_FOUND".into()));
    let method = (405, "METHOD_NOT_ALLOWED".into());
    assert_eq!(code("GET", feel, json!("")), method);
}

#[test]
fn an_application_can_bring_its_own_catalogue() {
    let home = Home::new();
    let path = home.path("catalogue.toml");
    std::fs::write(&path, "[events]\nlevel_up = { goal = 1.0 }").unwrap();
    let server = Server::start(&home, &["--catalog", path.to_str().unwrap()]);
    let event = json!({ "idempotency_key": "a", "event": "level_up" });
    let felt = server.ok("POST", "/v1/hearts/alba/feel", event);
    assert!(felt["emotions"]["joy"]["after"].as_f64() > felt["emotions"]["joy"]["before"].as_f64());
}

#[test]
fn the_api_never_listens_outside_this_machine() {
    let home = Home::new();
    for address in ["0.0.0.0:0", "[::1]:0"] {
        let error = home.fails(&["serve", "--http", address]);
        assert!(error.contains("127.0.0.1"), "{error}");
    }
    let mut command = home.command();
    command.args(["serve", "--http", "127.0.0.1:0"]);
    let output = command.env("HEARTAI_HTTP_TOKEN", "court").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("jeton"));
}
