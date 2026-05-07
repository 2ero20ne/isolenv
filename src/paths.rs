use std::path::PathBuf;

pub const CONFIG_FILE: &str = "isolenv.yaml";
pub const ISOLENV_DIR: &str = ".isolenv";
pub const LOCK_FILE: &str = ".isolenv/lock.json";

pub fn task_dir(task: &str) -> PathBuf {
    PathBuf::from(ISOLENV_DIR).join(task)
}

pub fn state_file(task: &str) -> PathBuf {
    task_dir(task).join("state.json")
}

/// Resolve `env.output` template by replacing `{task}` with the sanitized task id.
pub fn env_file(template: &str, task: &str) -> PathBuf {
    PathBuf::from(template.replace("{task}", task))
}
