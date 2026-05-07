use anyhow::{Context, Result, anyhow, bail};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::{
    compose,
    config::{self, CommandObject, CommandSpec, Config},
    env_file, guards, interpolate, paths, runner, sanitize, state,
};

pub fn run(task_arg: &str, command_name: &str, extra_args: &[String]) -> Result<ExitCode> {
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

    let spec = cfg
        .commands
        .get(command_name)
        .ok_or_else(|| anyhow!("command '{command_name}' is not defined in isolenv.yaml"))?;

    let resolved_for_interpolation: HashMap<String, String> = env_vars
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    let code = match spec {
        CommandSpec::Bare(s) => run_host(
            &cfg,
            command_name,
            s,
            None,
            &env_vars,
            &BTreeMap::new(),
            extra_args,
        )?,
        CommandSpec::Object(obj) => match obj {
            CommandObject {
                run: Some(r),
                cwd,
                env,
                parallel: None,
                container,
            } => {
                let extra = resolve_env_map(env, &resolved_for_interpolation)
                    .with_context(|| format!("commands.{command_name}.env"))?;
                if let Some(service) = container {
                    run_in_container(
                        &cfg,
                        &st,
                        command_name,
                        service,
                        r,
                        cwd.as_deref(),
                        &env_vars,
                        &extra,
                        extra_args,
                    )?
                } else {
                    run_host(
                        &cfg,
                        command_name,
                        r,
                        cwd.as_deref(),
                        &env_vars,
                        &extra,
                        extra_args,
                    )?
                }
            }
            CommandObject {
                parallel: Some(subs),
                run: None,
                ..
            } => {
                if !extra_args.is_empty() {
                    bail!(
                        "commands.{command_name}: extra args after `--` are not supported on parallel commands"
                    );
                }
                run_parallel_subs(
                    &cfg,
                    &st,
                    command_name,
                    subs,
                    &env_vars,
                    &resolved_for_interpolation,
                )?
            }
            _ => bail!("invalid command '{command_name}' (validation should have caught this)"),
        },
    };

    Ok(ExitCode::from(clamp(code)))
}

fn clamp(code: i32) -> u8 {
    if (0..=255).contains(&code) {
        code as u8
    } else {
        1
    }
}

fn resolve_env_map(
    env: &BTreeMap<String, String>,
    vars: &HashMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (k, v) in env {
        let resolved =
            interpolate::interpolate(v, vars).map_err(|e| anyhow!("interpolating '{k}': {e}"))?;
        out.insert(k.clone(), resolved);
    }
    Ok(out)
}

fn run_host(
    cfg: &Config,
    label: &str,
    run: &str,
    cwd: Option<&Path>,
    env_vars: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
    extra_args: &[String],
) -> Result<i32> {
    guards::check_forbidden_host_patterns(&cfg.guards, &merged(env_vars, extra))?;
    let cmd = build_host_command(run, cwd, cfg, env_vars, extra, label, extra_args)?;
    runner::run_single(cmd, label)
}

#[allow(clippy::too_many_arguments)]
fn run_in_container(
    cfg: &Config,
    st: &state::State,
    label: &str,
    service: &str,
    run: &str,
    workdir: Option<&Path>,
    env_vars: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
    extra_args: &[String],
) -> Result<i32> {
    guards::check_forbidden_host_patterns(&cfg.guards, &merged(env_vars, extra))?;
    let cmd = build_container_command(cfg, st, service, run, workdir, extra, label, extra_args)?;
    runner::run_single(cmd, label)
}

fn merged(
    env_vars: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = env_vars.clone();
    for (k, v) in extra {
        out.insert(k.clone(), v.clone());
    }
    out
}

fn build_host_command(
    run: &str,
    cwd: Option<&Path>,
    cfg: &Config,
    env_vars: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
    label: &str,
    extra_args: &[String],
) -> Result<Command> {
    let mut parts = shell_words::split(run)
        .with_context(|| format!("failed to parse 'run' for '{label}': {run}"))?;
    if parts.is_empty() {
        bail!("commands.{label}.run is empty");
    }
    parts.extend(extra_args.iter().cloned());
    let mut cmd = Command::new(&parts[0]);
    cmd.args(&parts[1..]);
    if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    runner::apply_env(&mut cmd, cfg, env_vars, extra);
    Ok(cmd)
}

#[allow(clippy::too_many_arguments)]
fn build_container_command(
    cfg: &Config,
    st: &state::State,
    service: &str,
    run: &str,
    workdir: Option<&Path>,
    extra: &BTreeMap<String, String>,
    label: &str,
    extra_args: &[String],
) -> Result<Command> {
    let compose_cfg = cfg
        .compose
        .as_ref()
        .ok_or_else(|| anyhow!("commands.{label}: container exec requires top-level 'compose:'"))?;
    let env_path = PathBuf::from(&st.env_file);
    if !env_path.exists() {
        bail!(
            "env file '{}' is missing; cannot run docker compose exec without --env-file",
            env_path.display()
        );
    }
    if st.compose_project_name.trim().is_empty() {
        bail!(
            "state for task '{}' has empty compose project name; refusing to run docker compose exec",
            st.task
        );
    }
    let mut parts = shell_words::split(run)
        .with_context(|| format!("failed to parse 'run' for '{label}': {run}"))?;
    if parts.is_empty() {
        bail!("commands.{label}.run is empty");
    }
    parts.extend(extra_args.iter().cloned());
    Ok(compose::exec_command(
        &compose_cfg.file,
        &env_path,
        &st.compose_project_name,
        service,
        workdir,
        extra,
        &parts,
    ))
}

fn run_parallel_subs(
    cfg: &Config,
    st: &state::State,
    parent_label: &str,
    subs: &[String],
    env_vars: &BTreeMap<String, String>,
    resolved_for_interpolation: &HashMap<String, String>,
) -> Result<i32> {
    let mut commands: Vec<(String, Command)> = Vec::new();
    for sub in subs {
        let spec = cfg.commands.get(sub).ok_or_else(|| {
            anyhow!("commands.{parent_label}: parallel sub '{sub}' is not defined")
        })?;
        let (run_str, cwd_opt, env_map, container_opt) = match spec {
            CommandSpec::Bare(s) => (s.clone(), None, BTreeMap::new(), None),
            CommandSpec::Object(CommandObject {
                run: Some(r),
                cwd,
                env,
                parallel: None,
                container,
            }) => (r.clone(), cwd.clone(), env.clone(), container.clone()),
            _ => bail!("commands.{parent_label}: parallel sub '{sub}' is not a runnable command"),
        };
        let extra = resolve_env_map(&env_map, resolved_for_interpolation)
            .with_context(|| format!("commands.{sub}.env"))?;
        guards::check_forbidden_host_patterns(&cfg.guards, &merged(env_vars, &extra))?;

        let cmd = if let Some(service) = container_opt.as_deref() {
            build_container_command(
                cfg,
                st,
                service,
                &run_str,
                cwd_opt.as_deref(),
                &extra,
                sub,
                &[],
            )?
        } else {
            build_host_command(
                &run_str,
                cwd_opt.as_deref(),
                cfg,
                env_vars,
                &extra,
                sub,
                &[],
            )?
        };
        commands.push((sub.clone(), cmd));
    }
    runner::run_parallel(commands)
}
