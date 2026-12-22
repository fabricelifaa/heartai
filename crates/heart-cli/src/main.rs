//! Commande `heartai` : serveur MCP et administration des cœurs.

use std::error::Error;
use std::fmt::Write as _;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use heart_core::{Personality, iso_date};
use heart_plugins::{Applied, Engine, now_ms, read_folder};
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
    /// Lance le serveur MCP sur l'entrée et la sortie standard.
    ///
    /// La variable HEARTAI_HEART choisit le cœur par défaut.
    Serve,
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

#[derive(Subcommand)]
enum HeartCommand {
    /// Crée un cœur.
    Create {
        id: String,
        #[arg(long, value_name = "NOM")]
        name: String,
        /// Fichier TOML contenant les cinq traits.
        #[arg(long, value_name = "FICHIER")]
        profile: PathBuf,
    },
    /// Liste les cœurs.
    List,
    /// Affiche la personnalité et l'humeur d'un cœur.
    Show { id: String },
    /// Remplace la personnalité d'un cœur.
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
        .with_target("heart_mcp", LevelFilter::INFO);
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
        Command::Serve => {
            serve(engine)?;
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

fn serve(engine: Engine) -> Result<(), Box<dyn Error>> {
    let default_heart = std::env::var("HEARTAI_HEART")
        .ok()
        .filter(|id| !id.is_empty());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let result = runtime.block_on(heart_mcp::serve_stdio(engine, default_heart));
    // Une lecture de `stdin` en attente ne doit pas retenir l'arrêt.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    result
}

fn read_profile(path: &Path) -> Result<Personality, Box<dyn Error>> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("lecture de {} : {error}", path.display()))?;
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
            let p = heart.personality;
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
            engine.set_personality(&id, &read_profile(&profile)?, now)?;
            writeln!(out, "Personnalité de {id} remplacée.")?;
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
