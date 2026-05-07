use anyhow::{Result, bail};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::{env_file, paths, sanitize, state};

pub fn run(task_arg: &str, export: bool) -> Result<ExitCode> {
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
    let vars = env_file::read(&env_path)?;
    let prefix = if export { "export " } else { "" };
    for (k, v) in &vars {
        // Reuse the same quoting logic that env_file::write applies, so output
        // round-trips through `eval` shell parsing for values containing
        // whitespace, quotes, `$`, `#`, or backslashes.
        let needs_quote = v.is_empty()
            || v.chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '#' | '$'));
        if needs_quote {
            let escaped = v.replace('\\', "\\\\").replace('"', "\\\"");
            println!("{prefix}{k}=\"{escaped}\"");
        } else {
            println!("{prefix}{k}={v}");
        }
    }
    Ok(ExitCode::SUCCESS)
}
