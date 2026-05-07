use anyhow::Result;
use std::io::Write;
use std::process::ExitCode;

use crate::commands::init::AGENTS_MD;

/// Print the canonical isolenv guidance snippet to stdout. Used to seed
/// AGENTS.md / CLAUDE.md, or to merge into an existing file:
///
///     isolenv print-agents              # view
///     isolenv print-agents >> AGENTS.md # append
///     isolenv print-agents > AGENTS.md  # overwrite
pub fn run() -> Result<ExitCode> {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(AGENTS_MD.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}
