use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct State {
    pub task: String,
    pub project: String,
    pub status: String,
    #[serde(rename = "composeProjectName")]
    pub compose_project_name: String,
    #[serde(rename = "envFile")]
    pub env_file: String,
    pub ports: BTreeMap<String, u16>,
    #[serde(rename = "createdAt")]
    pub created_at: DateTime<Utc>,
    #[serde(rename = "updatedAt")]
    pub updated_at: DateTime<Utc>,
}

pub fn read(path: &Path) -> Result<State> {
    let s =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    serde_json::from_str(&s).with_context(|| format!("failed to parse {}", path.display()))
}

pub fn write(path: &Path, state: &State) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut s = serde_json::to_string_pretty(state)?;
    s.push('\n');
    fs::write(path, s).with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}
