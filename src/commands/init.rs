use anyhow::{Context, Result};
use std::path::Path;
use std::process::ExitCode;

const ISOLENV_YAML: &str = r#"version: 1
project: my-project
# Omit `compose:` to skip Docker entirely. With `compose:` set, every
# `up`/`down`/`clean` runs `docker compose` against the file below.
compose:
  file: docker-compose.isolenv.yml
env:
  output: .isolenv/{task}/.env
  inherit:
    - PATH
    - HOME
    - SHELL
    - LANG
    - PNPM_HOME
    - NODE_OPTIONS
services:
  frontend:
    ports:
      FRONTEND_PORT:
        range: [3100, 3999]
    env:
      NEXT_PUBLIC_APP_URL: "http://localhost:${FRONTEND_PORT}"
      NEXT_PUBLIC_API_URL: "http://localhost:${BACKEND_PORT}"
  backend:
    ports:
      BACKEND_PORT:
        range: [4100, 4999]
    env:
      API_URL: "http://localhost:${BACKEND_PORT}"
  mysql:
    ports:
      DB_PORT:
        range: [33300, 33999]
    env:
      DATABASE_URL: "mysql://root:password@127.0.0.1:${DB_PORT}/app"
  redis:
    ports:
      REDIS_PORT:
        range: [36379, 36999]
    env:
      REDIS_URL: "redis://127.0.0.1:${REDIS_PORT}"
commands:
  migrate:
    run: pnpm --filter backend prisma migrate dev
  dev:frontend:
    run: pnpm --filter frontend dev
    env:
      PORT: "${FRONTEND_PORT}"
  dev:backend:
    run: pnpm --filter backend dev
    env:
      PORT: "${BACKEND_PORT}"
  dev:
    parallel:
      - dev:backend
      - dev:frontend
  test: pnpm test
guards:
  forbidEnvFiles:
    - .env.local
    - .env.production
  forbidHostPatterns:
    - rds.amazonaws.com
    - prod
    - production
    - staging
    - aurora
  requireComposeProjectName: true
"#;

const COMPOSE_YAML: &str = r#"services:
  mysql:
    image: mysql:8.4
    ports:
      - "${DB_PORT}:3306"
    environment:
      MYSQL_ROOT_PASSWORD: password
      MYSQL_DATABASE: app
    volumes:
      - mysql_data:/var/lib/mysql
  redis:
    image: redis:7
    ports:
      - "${REDIS_PORT}:6379"
volumes:
  mysql_data:
"#;

const GITIGNORE: &str = "*\n!.gitignore\n";

pub(crate) const AGENTS_MD: &str = r#"# Development environment (isolenv)

This project uses [`isolenv`](https://github.com/) to create isolated, parallel
development environments per task. **Always invoke project commands through
isolenv** — never run `docker compose` or framework commands directly against
this repo.

## Required workflow

```bash
isolenv up <task-id>                      # bring up dependencies
isolenv list-commands                     # see available commands and their target
isolenv exec <task-id> <command-name>     # run a configured command in the task env
isolenv exec <task-id> <cmd> -- <args>    # forward extra args
isolenv run <task-id> -- <command...>     # run an ad-hoc command in the task env
isolenv down <task-id>                    # stop containers (volumes preserved)
isolenv clean <task-id> --yes             # delete state + volumes
isolenv clean --all --yes                 # clean every task in this project
```

## Rules

- Do **not** run `docker compose up`, `docker compose down`, or
  `docker compose down -v` directly. Always go through `isolenv`.
- Do **not** create `.env.local`, `.env.production`, or any of the files in
  `guards.forbidEnvFiles`. They will block `exec` / `run`.
- Do **not** connect to production / staging databases. Use the URLs in
  `.isolenv/<task-id>/.env`.
- Do **not** hard-code ports like 3000, 4000, 3306, or 6379. Read them from
  `.isolenv/<task-id>/.env`, or use `isolenv exec` which injects them as env
  vars.
- Use `isolenv list-commands` to see what runs on the host vs. inside a
  container.
- Run `isolenv doctor` whenever something looks broken.

## State location

- `isolenv.yaml` — declarative config (services, ports, commands, guards).
- `docker-compose.isolenv.yml` — the compose file isolenv invokes.
- `.isolenv/<task-id>/.env` — per-task env file (auto-generated).
- `.isolenv/<task-id>/state.json` — per-task state, including ports and
  compose project name.
- `.isolenv/lock.json` — global port reservation table (do **not** edit by
  hand; it is protected by an OS-level file lock).
"#;

pub fn run(agents: bool) -> Result<ExitCode> {
    write_if_absent("isolenv.yaml", ISOLENV_YAML)?;
    write_if_absent("docker-compose.isolenv.yml", COMPOSE_YAML)?;
    write_if_absent(".isolenv/.gitignore", GITIGNORE)?;
    let mut agent_files_existed = false;
    if agents {
        for path in ["AGENTS.md", "CLAUDE.md"] {
            if Path::new(path).exists() {
                agent_files_existed = true;
            }
            write_if_absent(path, AGENTS_MD)?;
        }
    }
    println!();
    println!("isolenv initialized.");
    println!("Next steps:");
    println!("  1. Edit isolenv.yaml and docker-compose.isolenv.yml as needed.");
    println!("  2. isolenv up <task>");
    println!("  3. isolenv exec <task> dev");
    if !agents {
        println!();
        println!("Tip: re-run with `isolenv init --agents` to also generate AGENTS.md / CLAUDE.md");
        println!("for AI coding agents (existing files will not be overwritten).");
    } else if agent_files_existed {
        println!();
        println!("note: an existing AGENTS.md / CLAUDE.md was NOT overwritten.");
        println!("      To merge the canonical isolenv guidance into your existing file:");
        println!();
        println!("        isolenv print-agents              # view the snippet");
        println!("        isolenv print-agents >> AGENTS.md # or append it directly");
        println!();
        println!("      The snippet covers the workflow, the rules (don't run docker compose");
        println!("      directly, don't use .env.local, etc.), and the .isolenv/ layout.");
    }
    Ok(ExitCode::SUCCESS)
}

fn write_if_absent(path: &str, content: &str) -> Result<()> {
    let p = Path::new(path);
    if p.exists() {
        eprintln!("warning: {path} already exists, skipping");
        return Ok(());
    }
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    std::fs::write(p, content).with_context(|| format!("failed to write {path}"))?;
    println!("created {path}");
    Ok(())
}
