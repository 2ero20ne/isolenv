use anyhow::{Result, bail};
use chrono::Utc;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::{compose, config, paths, sanitize, state};

pub fn run(task_arg: &str) -> Result<ExitCode> {
    let cfg = config::load_from_cwd()?;
    let task = sanitize::task_id(task_arg);
    let state_path = paths::state_file(&task);
    if !state_path.exists() {
        bail!("no state for task '{task}' (have you run `isolenv up {task}`?)");
    }
    let mut st = state::read(&state_path)?;
    if cfg.uses_docker() {
        if st.compose_project_name.trim().is_empty() {
            bail!(
                "state for task '{task}' has empty compose project name; refusing to run docker compose"
            );
        }
        let env_path = PathBuf::from(&st.env_file);
        if !env_path.exists() {
            bail!(
                "env file '{}' is missing; cannot run docker compose without --env-file",
                env_path.display()
            );
        }
        let compose_cfg = cfg
            .compose
            .as_ref()
            .expect("uses_docker() implies compose.is_some()");
        compose::down(&compose_cfg.file, &env_path, &st.compose_project_name)?;
    }
    st.status = "stopped".into();
    st.updated_at = Utc::now();
    state::write(&state_path, &st)?;
    if cfg.uses_docker() {
        println!("Task '{task}' stopped (volumes preserved).");
    } else {
        println!("Task '{task}' marked stopped (no compose; nothing to stop).");
    }
    Ok(ExitCode::SUCCESS)
}
