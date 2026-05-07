use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

fn base_cmd(compose_file: &Path, env_file: &Path, project_name: &str) -> Command {
    // Defensive: never run compose without an explicit project name.
    assert!(
        !project_name.trim().is_empty(),
        "compose project name must not be empty"
    );
    let mut c = Command::new("docker");
    c.env("COMPOSE_PROJECT_NAME", project_name);
    c.arg("compose");
    c.arg("--env-file").arg(env_file);
    c.arg("-f").arg(compose_file);
    c
}

pub fn up(compose_file: &Path, env_file: &Path, project_name: &str) -> Result<()> {
    let mut c = base_cmd(compose_file, env_file, project_name);
    c.args(["up", "-d"]);
    let status = c
        .status()
        .with_context(|| {
            format!(
                "failed to spawn `docker compose ... up -d` (project={project_name}). Is Docker running?"
            )
        })?;
    if !status.success() {
        bail!(
            "docker compose up failed (project={project_name}, exit={})",
            status.code().unwrap_or(-1)
        );
    }
    Ok(())
}

pub fn down(compose_file: &Path, env_file: &Path, project_name: &str) -> Result<()> {
    let mut c = base_cmd(compose_file, env_file, project_name);
    c.arg("down");
    let status = c.status().with_context(|| {
        format!("failed to spawn `docker compose ... down` (project={project_name})")
    })?;
    if !status.success() {
        bail!(
            "docker compose down failed (project={project_name}, exit={})",
            status.code().unwrap_or(-1)
        );
    }
    Ok(())
}

pub fn down_volumes(compose_file: &Path, env_file: &Path, project_name: &str) -> Result<()> {
    if project_name.trim().is_empty() {
        bail!("refusing to run `docker compose down -v` without an explicit project name");
    }
    let mut c = base_cmd(compose_file, env_file, project_name);
    c.args(["down", "-v"]);
    let status = c.status().with_context(|| {
        format!("failed to spawn `docker compose ... down -v` (project={project_name})")
    })?;
    if !status.success() {
        bail!(
            "docker compose down -v failed (project={project_name}, exit={})",
            status.code().unwrap_or(-1)
        );
    }
    Ok(())
}

/// Build a `docker compose exec` command for an already-running service.
/// Always sets `COMPOSE_PROJECT_NAME`. The caller is responsible for invoking
/// `.status()` (so they can decide on stdio inheritance / output capture).
pub fn exec_command(
    compose_file: &Path,
    env_file: &Path,
    project_name: &str,
    service: &str,
    workdir: Option<&Path>,
    extra_env: &BTreeMap<String, String>,
    args: &[String],
) -> Command {
    let mut c = base_cmd(compose_file, env_file, project_name);
    c.arg("exec");
    if let Some(w) = workdir {
        c.arg("-w").arg(w);
    }
    for (k, v) in extra_env {
        c.arg("-e").arg(format!("{k}={v}"));
    }
    c.arg(service);
    for a in args {
        c.arg(a);
    }
    c
}

pub fn check_docker_available() -> Result<()> {
    let out = Command::new("docker")
        .arg("--version")
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .output()
        .context("docker not found in PATH")?;
    if !out.status.success() {
        bail!(
            "`docker --version` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

pub fn check_compose_available() -> Result<()> {
    let out = Command::new("docker")
        .args(["compose", "version"])
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .output()
        .context("`docker compose` plugin not available")?;
    if !out.status.success() {
        bail!(
            "`docker compose version` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}
