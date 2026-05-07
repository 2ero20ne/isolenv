use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use crate::{compose, config, env_file, guards, paths, ports, sanitize, state, wait};

pub fn run(task_arg: &str, no_start: bool) -> Result<ExitCode> {
    let cfg = config::load_from_cwd()?;
    let task = sanitize::task_id(task_arg);
    if task.is_empty() {
        bail!("task id '{task_arg}' sanitized to empty string");
    }
    if let Some(compose_cfg) = cfg.compose.as_ref()
        && !compose_cfg.file.exists()
    {
        bail!(
            "compose file not found: {} (run isolenv init or fix compose.file in isolenv.yaml)",
            compose_cfg.file.display()
        );
    }

    let compose_project_name = sanitize::compose_project_name(&cfg.project, &task);

    // Allocate ports, build env, and run guards while holding the lock. We
    // commit the lock file only once everything succeeds, so a failed `up`
    // does not leak port reservations.
    let (allocated, env_vars) = allocate_and_validate(&cfg, &task, &compose_project_name)?;

    let env_path = paths::env_file(&cfg.env.output, &task);
    env_file::write(&env_path, &env_vars)?;

    let initial_status = match (cfg.uses_docker(), no_start) {
        (false, _) => "running",
        (true, true) => "prepared",
        (true, false) => "starting",
    };

    let state_path = paths::state_file(&task);
    let now = Utc::now();
    let created_at = state::read(&state_path)
        .map(|s| s.created_at)
        .unwrap_or(now);
    let mut new_state = state::State {
        task: task.clone(),
        project: cfg.project.clone(),
        status: initial_status.into(),
        compose_project_name: compose_project_name.clone(),
        env_file: env_path.to_string_lossy().into_owned(),
        ports: allocated.clone(),
        created_at,
        updated_at: now,
    };
    state::write(&state_path, &new_state)?;

    if cfg.uses_docker() && !no_start {
        let compose_cfg = cfg.compose.as_ref().expect("uses_docker() implies compose");
        compose::up(&compose_cfg.file, &env_path, &compose_project_name)
            .with_context(|| {
                format!(
                    "failed to bring up dependency services for task '{task}'\n  compose file: {}\n  env file:     {}\n  project:      {}\nRun `isolenv doctor` for diagnostics, or `isolenv clean {task} --yes` to release the reserved ports.",
                    compose_cfg.file.display(),
                    env_path.display(),
                    compose_project_name
                )
            })?;
        wait::perform_waits(&cfg, &env_vars)?;
        new_state.status = "running".into();
        new_state.updated_at = Utc::now();
        state::write(&state_path, &new_state)?;
    }

    print_summary(
        &cfg,
        &task,
        &compose_project_name,
        &env_path,
        &allocated,
        &env_vars,
        no_start,
    );

    Ok(ExitCode::SUCCESS)
}

fn allocate_and_validate(
    cfg: &config::Config,
    task: &str,
    compose_project_name: &str,
) -> Result<(BTreeMap<String, u16>, BTreeMap<String, String>)> {
    let lock_path = Path::new(paths::LOCK_FILE);
    let mut guard = ports::LockGuard::acquire(lock_path)?;
    let mut lock = guard.read()?;
    let mut allocated: BTreeMap<String, u16> = BTreeMap::new();
    for (svc_name, svc) in &cfg.services {
        for (var_name, port_spec) in &svc.ports {
            let port = ports::allocate(&mut lock, task, var_name, port_spec.range)
                .with_context(|| format!("allocating {var_name} for service '{svc_name}'"))?;
            allocated.insert(var_name.clone(), port);
        }
    }
    let env_vars = env_file::build(cfg, task, compose_project_name, allocated.clone())?;
    guards::check_forbidden_host_patterns(&cfg.guards, &env_vars)?;
    guard.write(&lock)?;
    Ok((allocated, env_vars))
}

fn print_summary(
    cfg: &config::Config,
    task: &str,
    compose_project_name: &str,
    env_path: &Path,
    ports: &BTreeMap<String, u16>,
    env_vars: &BTreeMap<String, String>,
    no_start: bool,
) {
    println!();
    if no_start && cfg.uses_docker() {
        println!("Environment prepared (--no-start: docker compose was NOT started)");
    } else {
        println!("Environment ready");
    }
    println!("  Task:            {task}");
    println!("  Env file:        {}", env_path.display());
    if cfg.uses_docker() {
        println!("  Compose project: {compose_project_name}");
    }
    println!();
    if !ports.is_empty() {
        println!("Allocated ports:");
        for (k, v) in ports {
            println!("  {k}={v}");
        }
        println!();
    }
    let mut printed_header = false;
    for (svc_name, svc) in &cfg.services {
        if svc.env.is_empty() {
            continue;
        }
        if !printed_header {
            println!("Service env:");
            printed_header = true;
        }
        println!("  {svc_name}:");
        for k in svc.env.keys() {
            if let Some(v) = env_vars.get(k) {
                println!("    {k}={v}");
            }
        }
    }
}
