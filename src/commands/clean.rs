use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::{compose, config, paths, ports, sanitize, state};

pub fn run(task_arg: Option<&str>, all: bool, yes: bool) -> Result<ExitCode> {
    if all && task_arg.is_some() {
        bail!("`--all` and a task argument are mutually exclusive");
    }
    if !all && task_arg.is_none() {
        bail!("either a task name or `--all` is required");
    }
    let cfg = config::load_from_cwd()?;

    if all {
        clean_all(&cfg, yes)
    } else {
        clean_one(&cfg, task_arg.unwrap(), yes)
    }
}

fn clean_one(cfg: &config::Config, task_arg: &str, yes: bool) -> Result<ExitCode> {
    let task = sanitize::task_id(task_arg);
    let state_path = paths::state_file(&task);
    if !state_path.exists() {
        bail!("no state for task '{task}'");
    }
    let st = state::read(&state_path)?;
    do_clean(cfg, &st, yes)?;
    Ok(ExitCode::SUCCESS)
}

fn clean_all(cfg: &config::Config, yes: bool) -> Result<ExitCode> {
    let dir = Path::new(paths::ISOLENV_DIR);
    if !dir.exists() {
        println!("(no tasks)");
        return Ok(ExitCode::SUCCESS);
    }
    let mut states: Vec<state::State> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let state_path = entry.path().join("state.json");
        if !state_path.exists() {
            continue;
        }
        let read_result = state::read(&state_path);
        if let Ok(st) = read_result {
            states.push(st);
        }
    }
    if states.is_empty() {
        println!("(no tasks)");
        return Ok(ExitCode::SUCCESS);
    }
    states.sort_by(|a, b| a.task.cmp(&b.task));
    if !yes {
        let names: Vec<String> = states.iter().map(|s| s.task.clone()).collect();
        bail!(
            "refusing to clean without --yes\n\
             this will clean {} task(s): {}\n\
             Re-run with --yes to confirm.",
            names.len(),
            names.join(", ")
        );
    }
    let mut last_err: Option<anyhow::Error> = None;
    for st in &states {
        let clean_result = do_clean(cfg, st, true);
        if let Err(e) = clean_result {
            eprintln!("error cleaning '{}': {e:#}", st.task);
            last_err = Some(e);
        }
    }
    if let Some(e) = last_err {
        return Err(e);
    }
    Ok(ExitCode::SUCCESS)
}

fn do_clean(cfg: &config::Config, st: &state::State, yes: bool) -> Result<()> {
    let task = &st.task;
    if cfg.uses_docker() && st.compose_project_name.trim().is_empty() {
        bail!(
            "state for task '{task}' has empty compose project name; refusing to run docker compose down -v"
        );
    }
    if !yes {
        if cfg.uses_docker() {
            bail!(
                "refusing to clean without --yes\n\
                 this will run `docker compose down -v` for project '{}' and\n\
                 remove .isolenv/{}/. Re-run with --yes to confirm.",
                st.compose_project_name,
                task
            );
        } else {
            bail!(
                "refusing to clean without --yes\n\
                 this will release ports and remove .isolenv/{task}/. Re-run with --yes to confirm."
            );
        }
    }

    if cfg.uses_docker() {
        let env_path = PathBuf::from(&st.env_file);
        let compose_cfg = cfg
            .compose
            .as_ref()
            .expect("uses_docker() implies compose.is_some()");
        if env_path.exists() {
            compose::down_volumes(&compose_cfg.file, &env_path, &st.compose_project_name)?;
        } else {
            eprintln!(
                "warning: env file '{}' is missing; skipping `docker compose down -v` for project '{}'.\n\
                 You may need to remove its volumes manually.",
                env_path.display(),
                st.compose_project_name
            );
        }
    }

    {
        let mut guard = ports::LockGuard::acquire(Path::new(paths::LOCK_FILE))?;
        let mut lock = guard.read()?;
        ports::release_task(&mut lock, task);
        guard.write(&lock)?;
    }

    let task_dir = paths::task_dir(task);
    if task_dir.exists() {
        std::fs::remove_dir_all(&task_dir)?;
    }
    if cfg.uses_docker() {
        println!(
            "Task '{task}' cleaned (compose project '{}' down -v, ports released, .isolenv/{task} removed).",
            st.compose_project_name
        );
    } else {
        println!("Task '{task}' cleaned (no compose; ports released, .isolenv/{task} removed).");
    }
    Ok(())
}
