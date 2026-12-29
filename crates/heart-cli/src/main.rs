//! Commande `heartai` : serveur MCP et administration des cœurs.

use std::error::Error;
use std::fmt::Write as _;
use std::io::{ErrorKind, Write as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use heart_engine::{Applied, Catalog, Engine, Profile, hex, iso_date, now_ms, read_folder};
use heart_mcp::Ended;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Donne à un modèle d'IA une personnalité stable et des émotions simulées.
#[derive(Parser)]
#[command(name = "heartai", version)]
struct Cli {
    /// Fichier de base de données (local, jamais sur un disque réseau).
    #[arg(long, global = true, value_name = "CHEMIN", env = "HEARTAI_DB")]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lance le serveur MCP sur l'entrée et la sortie standard, et l'API HTTP avec --http.
    ///
    /// La variable HEARTAI_HEART choisit le cœur par défaut du serveur MCP.
    /// HEARTAI_HTTP_TOKEN fixe le jeton de l'API ; sans elle, un jeton est créé
    /// à chaque lancement et affiché sur la sortie d'erreur.
    Serve(ServeArgs),
    /// Gère les cœurs.
    #[command(subcommand)]
    Heart(HeartCommand),
    /// Branche et débranche des émotions.
    #[command(subcommand)]
    Plugin(PluginCommand),
    /// Consulte et efface les souvenirs.
    #[command(subcommand)]
    Memory(MemoryCommand),
    /// Écrit l'état, le journal et les souvenirs d'un cœur en JSON.
    Export { id: String },
    /// Recalcule l'état d'un cœur et signale tout écart.
    Replay { id: String },
}

#[derive(Args)]
struct ServeArgs {
    /// Ajoute l'API HTTP au serveur MCP, par exemple sur 127.0.0.1:7878.
    #[arg(long, value_name = "ADRESSE")]
    http: Option<SocketAddr>,
    /// Catalogue TOML de l'application, à la place de celui livré.
    #[arg(long, value_name = "FICHIER", requires = "http")]
    catalog: Option<PathBuf>,
    /// Page web autorisée à appeler l'API, par exemple http://localhost:3000.
    #[arg(long, value_name = "ORIGINE", requires = "http")]
    allow_origin: Vec<String>,
}

#[derive(Subcommand)]
enum HeartCommand {
    /// Crée un cœur.
    Create {
        id: String,
        #[arg(long, value_name = "NOM")]
        name: String,
        /// Fichier TOML contenant les cinq traits et les réglages facultatifs.
        #[arg(long, value_name = "FICHIER")]
        profile: PathBuf,
    },
    /// Liste les cœurs.
    List,
    /// Affiche la personnalité et l'humeur d'un cœur.
    Show { id: String },
    /// Remplace la personnalité et les réglages d'un cœur.
    SetProfile { id: String, profile: PathBuf },
    /// Supprime un cœur et toutes ses données, définitivement.
    Delete { id: String },
}

#[derive(Subcommand)]
enum PluginCommand {
    /// Vérifie, enregistre et active l'émotion décrite dans un dossier.
    Add { folder: PathBuf },
    /// Liste les versions installées.
    List,
    /// Débranche une émotion en gardant son dernier état.
    Disable { id: String },
    /// Rebranche une émotion.
    Enable { id: String },
}

#[derive(Subcommand)]
enum MemoryCommand {
    /// Liste les souvenirs d'un cœur.
    List { id: String },
    /// Efface un souvenir et son texte dans le journal.
    Delete { id: String, number: i64 },
}

fn main() -> ExitCode {
    init_logs();
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Erreur : {error}");
            ExitCode::FAILURE
        }
    }
}

/// Tous les journaux vont sur `stderr` : `stdout` est réservé à MCP. rmcp écrit
/// le contenu des messages au niveau `trace` : il reste limité à `warn`.
fn init_logs() {
    let filter = Targets::new()
        .with_default(LevelFilter::WARN)
        .with_target("heart_mcp", LevelFilter::INFO)
        .with_target("heart_http", LevelFilter::INFO);
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(false),
        )
        .with(filter)
        .init();
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn Error>> {
    let path = match cli.db {
        Some(path) => path,
        None => default_database()?,
    };
    let mut engine = Engine::open(&path, now_ms())
        .map_err(|error| format!("ouverture de {} : {error}", path.display()))?;
    let mut code = ExitCode::SUCCESS;
    let output = match cli.command {
        Command::Serve(args) => {
            serve(engine, &path, args)?;
            String::new()
        }
        Command::Heart(command) => heart(&mut engine, command)?,
        Command::Plugin(command) => plugin(&mut engine, command)?,
        Command::Memory(command) => memory(&mut engine, command)?,
        Command::Export { id } => serde_json::to_string_pretty(&engine.export(&id)?)? + "\n",
        Command::Replay { id } => {
            let report = engine.replay(&id)?;
            if report.gaps.is_empty() {
                format!("{} entrées rejouées, aucun écart.\n", report.entries)
            } else {
                code = ExitCode::FAILURE;
                let count = report.gaps.len();
                format!("{count} écart(s) :\n- {}\n", report.gaps.join("\n- "))
            }
        }
    };
    match std::io::stdout().write_all(output.as_bytes()) {
        // Le lecteur a fermé le tube, par exemple `heartai export rex | head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => {}
        result => result?,
    }
    Ok(code)
}

fn default_database() -> Result<PathBuf, Box<dyn Error>> {
    let folder = dirs::data_local_dir()
        .ok_or("dossier de données introuvable : précisez --db")?
        .join("heartai");
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join("heartai.db"))
}

fn serve(engine: Engine, path: &Path, args: ServeArgs) -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let mcp = heart_mcp::serve_stdio(engine, variable("HEARTAI_HEART"));
    let result = match args.http {
        Some(address) => {
            let settings = http_settings(args.catalog.as_deref(), args.allow_origin)?;
            // Chaque service a sa connexion : ils se partagent la base comme le
            // feraient deux processus.
            let engine = Engine::open(path, now_ms())?;
            let ready = |address| eprintln!("API HTTP : http://{address}/v1");
            let http = heart_http::serve(engine, address, settings, ready);
            runtime.block_on(serve_both(mcp, http))
        }
        None => runtime.block_on(mcp).and_then(|ended| match ended {
            Ended::ClientLeft => Ok(()),
            Ended::NoClient => Err("aucun client MCP sur l'entrée standard".into()),
        }),
    };
    // Une lecture de `stdin` en attente ne doit pas retenir l'arrêt.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    result
}

/// Sert MCP et HTTP ensemble. Le départ du client MCP, qui a lancé ce processus,
/// arrête tout. Sans client MCP, par exemple pour un jeu, l'API reste seule.
async fn serve_both(
    mcp: impl Future<Output = Result<Ended, Box<dyn Error>>>,
    http: impl Future<Output = Result<(), Box<dyn Error>>>,
) -> Result<(), Box<dyn Error>> {
    tokio::pin!(http);
    tokio::select! {
        result = &mut http => result,
        ended = mcp => match ended? {
            Ended::ClientLeft => Ok(()),
            Ended::NoClient => http.await,
        },
    }
}

/// Variable d'environnement, si elle n'est pas vide.
fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn http_settings(
    catalog: Option<&Path>,
    allowed_origins: Vec<String>,
) -> Result<heart_http::Settings, Box<dyn Error>> {
    let catalog = match catalog {
        Some(path) => Catalog::parse(&read_text(path)?)
            .map_err(|error| format!("{} : {error}", path.display()))?,
        None => Catalog::builtin()?,
    };
    let token = match variable("HEARTAI_HTTP_TOKEN") {
        Some(token) => token,
        None => {
            let mut bytes = [0; 32];
            getrandom::fill(&mut bytes)?;
            let token = hex(&bytes);
            eprintln!("Jeton de ce lancement : {token}");
            token
        }
    };
    Ok(heart_http::Settings {
        token,
        catalog,
        allowed_origins,
    })
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("lecture de {} : {error}", path.display()))
}

fn read_profile(path: &Path) -> Result<Profile, Box<dyn Error>> {
    let text = read_text(path)?;
    Ok(toml::from_str(&text).map_err(|error| format!("{} : {error}", path.display()))?)
}

fn heart(engine: &mut Engine, command: HeartCommand) -> Result<String, Box<dyn Error>> {
    let now = now_ms();
    let mut out = String::new();
    match command {
        HeartCommand::Create { id, name, profile } => {
            engine.create_heart(&id, &name, &read_profile(&profile)?, now)?;
            writeln!(out, "Cœur {id} créé.")?;
        }
        HeartCommand::List => {
            for heart in engine.hearts()? {
                let created = iso_date(heart.created_ms);
                writeln!(out, "{:<20} {:<20} créé le {created}", heart.id, heart.name)?;
            }
        }
        HeartCommand::Show { id } => {
            let heart = engine.heart(&id)?;
            let mood = engine.state(&id, now)?;
            let p = heart.profile.personality;
            writeln!(out, "{} ({})\n\nPersonnalité", heart.name, heart.id)?;
            for (name, value) in [
                ("openness", p.openness),
                ("conscientiousness", p.conscientiousness),
                ("extraversion", p.extraversion),
                ("agreeableness", p.agreeableness),
                ("neuroticism", p.neuroticism),
            ] {
                writeln!(out, "  {name:<20} {value:.2}")?;
            }
            let surprise = heart.profile.unpredictability;
            let impulses = if heart.profile.impulses { "oui" } else { "non" };
            writeln!(out, "\nRéglages")?;
            writeln!(out, "  {:<20} {surprise:.2}", "unpredictability")?;
            writeln!(out, "  {:<20} {impulses}", "impulses")?;
            writeln!(out, "\nHumeur simulée")?;
            for emotion in mood.emotions {
                writeln!(
                    out,
                    "  {:<20} {:.4}  (base {:.4})",
                    emotion.name, emotion.intensity, emotion.baseline
                )?;
            }
            for hint in mood.tone_hints {
                writeln!(out, "\nConseil de ton : {hint}")?;
            }
        }
        HeartCommand::SetProfile { id, profile } => {
            engine.set_profile(&id, &read_profile(&profile)?, now)?;
            writeln!(out, "Profil de {id} remplacé.")?;
        }
        HeartCommand::Delete { id } => {
            engine.delete_heart(&id)?;
            writeln!(out, "Cœur {id} supprimé.")?;
        }
    }
    Ok(out)
}

fn plugin(engine: &mut Engine, command: PluginCommand) -> Result<String, Box<dyn Error>> {
    let now = now_ms();
    let report = |applied: Applied, done: &str, already: &str| {
        let Applied { id, version, .. } = &applied;
        if applied.changed {
            format!("{id} {version} {done} (révision {}).\n", applied.revision)
        } else {
            format!("{id} {version} {already}.\n")
        }
    };
    Ok(match command {
        PluginCommand::Add { folder } => report(
            engine.add_plugin(&read_folder(&folder)?, now)?,
            "branché",
            "était déjà branché",
        ),
        PluginCommand::Enable { id } => report(
            engine.enable_plugin(&id, now)?,
            "rebranché",
            "était déjà branché",
        ),
        PluginCommand::Disable { id } => report(
            engine.disable_plugin(&id, now)?,
            "débranché",
            "était déjà débranché",
        ),
        PluginCommand::List => {
            let mut out = String::new();
            for plugin in engine.plugins()? {
                let state = if plugin.active {
                    "branché"
                } else {
                    "débranché"
                };
                let format = if plugin.wasm { "wasm" } else { "toml" };
                writeln!(
                    out,
                    "{:<32} {:<12} {format}  {state}",
                    plugin.id, plugin.version
                )?;
            }
            out
        }
    })
}

fn memory(engine: &mut Engine, command: MemoryCommand) -> Result<String, Box<dyn Error>> {
    let mut out = String::new();
    match command {
        MemoryCommand::List { id } => {
            for memory in engine.memories(&id)? {
                writeln!(
                    out,
                    "{:>6}  {}  {:.2}  {}",
                    memory.id,
                    iso_date(memory.at_ms),
                    memory.salience,
                    memory.summary
                )?;
            }
        }
        MemoryCommand::Delete { id, number } => {
            if !engine.delete_memory(&id, number)? {
                return Err(format!("{id} n'a pas de souvenir numéro {number}").into());
            }
            writeln!(out, "Souvenir {number} effacé.")?;
        }
    }
    Ok(out)
}
