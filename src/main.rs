mod commands;
mod compose;
mod config;
mod env_file;
mod guards;
mod interpolate;
mod paths;
mod ports;
mod runner;
mod sanitize;
mod state;
mod wait;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "isolenv",
    version,
    about = "Isolated runtime manager for parallel development environments"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Generate skeleton config files in the current directory.
    Init {
        /// Also generate AGENTS.md and CLAUDE.md with isolenv usage rules
        /// for AI coding agents. Existing files are NOT overwritten.
        #[arg(long)]
        agents: bool,
    },
    /// Allocate ports, generate env, and start dependency services for a task.
    Up {
        task: String,
        /// Allocate ports / write env / persist state, but do NOT run `docker compose up`.
        /// Useful for previewing a task or for environments without Docker yet running.
        #[arg(long)]
        no_start: bool,
    },
    /// Stop dependency services for a task. Volumes are preserved.
    Down { task: String },
    /// Stop services and remove volumes / state for a task.
    Clean {
        /// Task to clean. Omit when using `--all`.
        task: Option<String>,
        /// Clean every managed task in this project.
        #[arg(long)]
        all: bool,
        /// Required for non-interactive cleanup.
        #[arg(long)]
        yes: bool,
    },
    /// Run a named command from isolenv.yaml inside the task env.
    Exec {
        task: String,
        command_name: String,
        /// Extra arguments forwarded to the command (use `--` to separate).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        extra_args: Vec<String>,
    },
    /// Run an arbitrary command inside the task env.
    Run {
        task: String,
        /// Command to execute. Use `--` to separate from isolenv flags.
        #[arg(trailing_var_arg = true, required = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// List managed tasks.
    Status,
    /// Diagnose configuration and environment.
    Doctor,
    /// List commands defined in isolenv.yaml and their target (host / container / parallel).
    ListCommands,
    /// Print the resolved env file for a task to stdout (KEY=VALUE per line).
    PrintEnv {
        task: String,
        /// Prefix each line with `export ` so output is suitable for `eval`.
        #[arg(long)]
        export: bool,
    },
    /// Print the canonical AGENTS.md / CLAUDE.md snippet to stdout. Useful to
    /// merge isolenv guidance into an existing AGENTS.md without overwriting it.
    PrintAgents,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Cmd::Init { agents } => commands::init::run(agents),
        Cmd::Up { task, no_start } => commands::up::run(&task, no_start),
        Cmd::Down { task } => commands::down::run(&task),
        Cmd::Clean { task, all, yes } => commands::clean::run(task.as_deref(), all, yes),
        Cmd::Exec {
            task,
            command_name,
            extra_args,
        } => commands::exec::run(&task, &command_name, &extra_args),
        Cmd::Run { task, command } => commands::run::run(&task, &command),
        Cmd::Status => commands::status::run(),
        Cmd::Doctor => commands::doctor::run(),
        Cmd::ListCommands => commands::list_commands::run(),
        Cmd::PrintEnv { task, export } => commands::print_env::run(&task, export),
        Cmd::PrintAgents => commands::print_agents::run(),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}
