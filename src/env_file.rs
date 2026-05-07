use anyhow::{Context, Result, anyhow, bail};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use crate::config::Config;
use crate::interpolate::{self, InterpolateError};

/// Build the full env var map for a task. The map combines:
///   1. Internal vars (ISOLENV_TASK / ISOLENV_PROJECT / ISOLENV_COMPOSE_PROJECT)
///   2. All allocated port vars
///   3. All `services.*.env` entries, with `${VAR}` interpolation against the
///      union of (1)+(2) plus already-resolved entries from (3).
pub fn build(
    cfg: &Config,
    task: &str,
    compose_project_name: &str,
    ports: BTreeMap<String, u16>,
) -> Result<BTreeMap<String, String>> {
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let mut resolved: HashMap<String, String> = HashMap::new();

    let internals = [
        ("ISOLENV_TASK".to_string(), task.to_string()),
        ("ISOLENV_PROJECT".to_string(), cfg.project.clone()),
        (
            "ISOLENV_COMPOSE_PROJECT".to_string(),
            compose_project_name.to_string(),
        ),
    ];
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for (k, v) in &internals {
        vars.insert(k.clone(), v.clone());
        resolved.insert(k.clone(), v.clone());
        taken.insert(k.clone());
    }
    for (k, v) in &ports {
        if !taken.insert(k.clone()) {
            bail!("port var '{k}' clashes with an internal var");
        }
        vars.insert(k.clone(), v.to_string());
        resolved.insert(k.clone(), v.to_string());
    }
    let mut pending: Vec<(String, String)> = Vec::new();
    for (svc_name, svc) in &cfg.services {
        for (k, v) in &svc.env {
            if !taken.insert(k.clone()) {
                bail!(
                    "env var '{k}' (service '{svc_name}') clashes with another env/port/internal var"
                );
            }
            pending.push((k.clone(), v.clone()));
        }
    }

    while !pending.is_empty() {
        let prev_len = pending.len();
        let mut next_pending = Vec::new();
        for (k, v) in pending.drain(..) {
            match interpolate::interpolate(&v, &resolved) {
                Ok(rv) => {
                    vars.insert(k.clone(), rv.clone());
                    resolved.insert(k, rv);
                }
                Err(InterpolateError::Undefined(_)) => {
                    next_pending.push((k, v));
                }
                Err(e) => return Err(anyhow!("env interpolation failed for '{k}': {e}")),
            }
        }
        pending = next_pending;
        if pending.len() == prev_len {
            // No progress this round → at least one var has an unresolvable reference.
            let (k, v) = pending.into_iter().next().unwrap();
            match interpolate::interpolate(&v, &resolved) {
                Err(InterpolateError::Undefined(name)) => {
                    bail!("env var '{k}' references undefined variable '{name}'");
                }
                _ => bail!("could not resolve env var '{k}' = '{v}'"),
            }
        }
    }

    Ok(vars)
}

pub fn write(path: &Path, vars: &BTreeMap<String, String>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut s = String::new();
    for (k, v) in vars {
        let needs_quote = v.is_empty()
            || v.chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '#' | '$'));
        if needs_quote {
            let escaped = v.replace('\\', "\\\\").replace('"', "\\\"");
            s.push_str(&format!("{k}=\"{escaped}\"\n"));
        } else {
            s.push_str(&format!("{k}={v}\n"));
        }
    }
    fs::write(path, s).with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

pub fn read(path: &Path) -> Result<BTreeMap<String, String>> {
    let raw =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mut out = BTreeMap::new();
    for (i, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (k, v) = match trimmed.split_once('=') {
            Some(kv) => kv,
            None => bail!("{}: invalid line {}: missing '='", path.display(), i + 1),
        };
        let key = k.trim().to_string();
        out.insert(key, parse_value(v));
    }
    Ok(out)
}

fn parse_value(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CommandObject, CommandSpec};

    fn cfg_with_services(yaml: &str) -> Config {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn builds_internals_and_ports() {
        let cfg: Config = cfg_with_services(
            r#"
version: 1
project: p

compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
"#,
        );
        let mut ports = BTreeMap::new();
        ports.insert("APP_PORT".into(), 3001);
        let vars = build(&cfg, "issue-1", "isolenv_p_issue_1", ports).unwrap();
        assert_eq!(vars.get("ISOLENV_TASK").unwrap(), "issue-1");
        assert_eq!(vars.get("ISOLENV_PROJECT").unwrap(), "p");
        assert_eq!(
            vars.get("ISOLENV_COMPOSE_PROJECT").unwrap(),
            "isolenv_p_issue_1"
        );
        assert_eq!(vars.get("APP_PORT").unwrap(), "3001");
    }

    #[test]
    fn interpolates_service_envs() {
        let cfg: Config = cfg_with_services(
            r#"
version: 1
project: p

compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
services:
  mysql:
    ports:
      DB_PORT:
        range: [33000, 33999]
    env:
      DATABASE_URL: "mysql://root:password@127.0.0.1:${DB_PORT}/app"
"#,
        );
        let mut ports = BTreeMap::new();
        ports.insert("DB_PORT".into(), 33124);
        let vars = build(&cfg, "t", "isolenv_p_t", ports).unwrap();
        assert_eq!(
            vars.get("DATABASE_URL").unwrap(),
            "mysql://root:password@127.0.0.1:33124/app"
        );
    }

    #[test]
    fn errors_on_undefined_reference() {
        let cfg: Config = cfg_with_services(
            r#"
version: 1
project: p

compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
services:
  s:
    env:
      X: "${MISSING}"
"#,
        );
        let err = build(&cfg, "t", "isolenv_p_t", BTreeMap::new()).unwrap_err();
        assert!(err.to_string().contains("MISSING"));
    }

    #[test]
    fn write_then_read_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        let mut vars = BTreeMap::new();
        vars.insert("FOO".into(), "bar".into());
        vars.insert("URL".into(), "http://localhost:3000".into());
        vars.insert("WITH_SPACE".into(), "hello world".into());
        write(&path, &vars).unwrap();
        let read_back = read(&path).unwrap();
        assert_eq!(read_back, vars);
        // make sure CommandObject is still importable (compile-only)
        let _ = std::any::type_name::<CommandSpec>();
        let _ = std::any::type_name::<CommandObject>();
    }
}
