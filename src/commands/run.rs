use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use crate::{config, env_file, guards, paths, runner, sanitize, state};

pub fn run(task_arg: &str, command: &[String]) -> Result<ExitCode> {
    if command.is_empty() {
        bail!("no command provided");
    }
    let cfg = config::load_from_cwd()?;
    let task = sanitize::task_id(task_arg);
    let state_path = paths::state_file(&task);
    if !state_path.exists() {
        bail!("no state for task '{task}' (run `isolenv up {task}` first)");
    }
    let st = state::read(&state_path)?;
    let env_path = PathBuf::from(&st.env_file);
    if !env_path.exists() {
        bail!("env file '{}' is missing", env_path.display());
    }
    let env_vars = env_file::read(&env_path)?;

    guards::check_forbidden_env_files(&cfg.guards)?;
    guards::check_forbidden_host_patterns(&cfg.guards, &env_vars)?;

    let program = &command[0];
    let mut cmd = Command::new(program);
    cmd.args(&command[1..]);
    runner::apply_env(&mut cmd, &cfg, &env_vars, &BTreeMap::new());
    let code = runner::run_single(cmd, program)?;
    Ok(ExitCode::from(clamp_exit_code(code)))
}

fn clamp_exit_code(code: i32) -> u8 {
    if (0..=255).contains(&code) {
        code as u8
    } else {
        1
    }
}
