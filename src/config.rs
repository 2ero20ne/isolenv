use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub project: String,
    /// When set, isolenv runs `docker compose` for `up`/`down`/`clean`. When
    /// absent, it skips Docker entirely (effectively the old "local-only"
    /// mode). Per-command `container:` requires this to be set.
    #[serde(default)]
    pub compose: Option<Compose>,
    pub env: EnvConfig,
    #[serde(default)]
    pub services: BTreeMap<String, Service>,
    #[serde(default)]
    pub commands: BTreeMap<String, CommandSpec>,
    #[serde(default)]
    pub guards: Guards,
}

impl Config {
    pub fn uses_docker(&self) -> bool {
        self.compose.is_some()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compose {
    pub file: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvConfig {
    pub output: String,
    /// Allowlist of host env vars to inherit. `None` means inherit current process env.
    #[serde(default)]
    pub inherit: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Service {
    #[serde(default)]
    pub ports: BTreeMap<String, PortSpec>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub wait: Option<WaitSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitSpec {
    #[serde(default)]
    pub tcp: Option<String>,
    #[serde(default)]
    pub http: Option<String>,
    #[serde(default = "default_wait_timeout", rename = "timeoutSeconds")]
    pub timeout_seconds: u64,
}

fn default_wait_timeout() -> u64 {
    60
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortSpec {
    pub range: (u16, u16),
}

/// Command definition — supports three shapes:
/// 1. bare string: `name: "pnpm test"`
/// 2. object with `run` (and optional `cwd`/`env`)
/// 3. object with `parallel: [<sub>...]`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum CommandSpec {
    Bare(String),
    Object(CommandObject),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandObject {
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub parallel: Option<Vec<String>>,
    /// When set, the command runs via `docker compose exec <service> ...`
    /// instead of being spawned on the host. Requires top-level `compose:`
    /// to be configured.
    #[serde(default)]
    pub container: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guards {
    #[serde(default, rename = "forbidEnvFiles")]
    pub forbid_env_files: Vec<String>,
    #[serde(default, rename = "forbidHostPatterns")]
    pub forbid_host_patterns: Vec<String>,
    #[serde(default = "default_true", rename = "requireComposeProjectName")]
    pub require_compose_project_name: bool,
}

impl Default for Guards {
    fn default() -> Self {
        Self {
            forbid_env_files: Vec::new(),
            forbid_host_patterns: Vec::new(),
            require_compose_project_name: true,
        }
    }
}

fn default_true() -> bool {
    true
}

pub fn load_from_cwd() -> Result<Config> {
    load(Path::new(crate::paths::CONFIG_FILE))
}

pub fn load(path: &Path) -> Result<Config> {
    if !path.exists() {
        bail!(
            "{} not found in current directory. Run `isolenv init` to create a skeleton.",
            path.display()
        );
    }
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let cfg: Config = serde_yaml::from_str(&raw)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    validate(&cfg).with_context(|| format!("invalid config in {}", path.display()))?;
    Ok(cfg)
}

pub fn validate(cfg: &Config) -> Result<()> {
    if cfg.version != 1 {
        bail!("unsupported config version: {} (expected 1)", cfg.version);
    }
    if cfg.project.trim().is_empty() {
        bail!("'project' must not be empty");
    }
    if !cfg.env.output.contains("{task}") {
        bail!("env.output must contain the literal '{{task}}' placeholder");
    }
    if let Some(allow) = &cfg.env.inherit {
        for k in allow {
            if k.is_empty() {
                bail!("env.inherit contains an empty entry");
            }
        }
    }
    // ports
    let mut seen_port_var: BTreeMap<String, String> = BTreeMap::new();
    for (svc_name, svc) in &cfg.services {
        for (var_name, port) in &svc.ports {
            if !is_valid_var_name(var_name) {
                bail!(
                    "services.{svc_name}.ports.{var_name}: invalid variable name (must match [A-Z_][A-Z0-9_]*)"
                );
            }
            if port.range.0 == 0 {
                bail!("services.{svc_name}.ports.{var_name}.range start must be > 0");
            }
            if port.range.0 > port.range.1 {
                bail!(
                    "services.{svc_name}.ports.{var_name}.range start ({}) > end ({})",
                    port.range.0,
                    port.range.1
                );
            }
            if let Some(other) = seen_port_var.insert(var_name.clone(), svc_name.clone()) {
                bail!(
                    "port variable '{var_name}' is defined in both services '{other}' and '{svc_name}'"
                );
            }
        }
    }
    // service envs: variable names sane
    for (svc_name, svc) in &cfg.services {
        for k in svc.env.keys() {
            if !is_valid_var_name(k) {
                bail!(
                    "services.{svc_name}.env.{k}: invalid variable name (must match [A-Z_][A-Z0-9_]*)"
                );
            }
        }
    }
    // wait probes
    for (svc_name, svc) in &cfg.services {
        if let Some(w) = &svc.wait {
            match (&w.tcp, &w.http) {
                (None, None) => {
                    bail!("services.{svc_name}.wait: must define exactly one of `tcp` or `http`")
                }
                (Some(_), Some(_)) => {
                    bail!("services.{svc_name}.wait: `tcp` and `http` are mutually exclusive")
                }
                _ => {}
            }
            if w.timeout_seconds == 0 {
                bail!("services.{svc_name}.wait.timeoutSeconds must be > 0");
            }
        }
    }
    // commands
    for (cname, spec) in &cfg.commands {
        match spec {
            CommandSpec::Bare(s) => {
                if s.trim().is_empty() {
                    bail!("commands.{cname}: empty run string");
                }
            }
            CommandSpec::Object(obj) => {
                match (&obj.run, &obj.parallel) {
                    (Some(_), Some(_)) => {
                        bail!("commands.{cname}: cannot have both 'run' and 'parallel'")
                    }
                    (None, None) => {
                        bail!("commands.{cname}: must define either 'run' or 'parallel'")
                    }
                    (Some(r), None) => {
                        if r.trim().is_empty() {
                            bail!("commands.{cname}: empty 'run'");
                        }
                    }
                    (None, Some(subs)) => {
                        if subs.is_empty() {
                            bail!("commands.{cname}: empty 'parallel' list");
                        }
                        if !obj.env.is_empty() || obj.cwd.is_some() {
                            bail!(
                                "commands.{cname}: 'env' and 'cwd' are not allowed on parallel commands; set them on the sub-commands"
                            );
                        }
                        if obj.container.is_some() {
                            bail!(
                                "commands.{cname}: 'container' is not allowed on parallel commands; set it on the sub-commands"
                            );
                        }
                    }
                }
                if let Some(svc) = &obj.container {
                    if svc.trim().is_empty() {
                        bail!("commands.{cname}: 'container' must not be empty");
                    }
                    if cfg.compose.is_none() {
                        bail!(
                            "commands.{cname}: 'container: {svc}' requires top-level 'compose:' to be set"
                        );
                    }
                }
            }
        }
    }
    // resolve parallel sub-command references
    for (cname, spec) in &cfg.commands {
        if let CommandSpec::Object(CommandObject {
            parallel: Some(subs),
            ..
        }) = spec
        {
            for sub in subs {
                let sub_spec = cfg.commands.get(sub).ok_or_else(|| {
                    anyhow!("commands.{cname}: parallel sub-command '{sub}' is not defined")
                })?;
                if matches!(
                    sub_spec,
                    CommandSpec::Object(CommandObject {
                        parallel: Some(_),
                        ..
                    })
                ) {
                    bail!(
                        "commands.{cname}: parallel sub-command '{sub}' is itself a parallel command (nesting not supported)"
                    );
                }
            }
        }
    }
    Ok(())
}

fn is_valid_var_name(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_uppercase() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> Result<Config> {
        let cfg: Config = serde_yaml::from_str(yaml).context("parse")?;
        validate(&cfg)?;
        Ok(cfg)
    }

    fn minimal() -> &'static str {
        r#"
version: 1
project: meet-agent
compose:
  file: docker-compose.isolenv.yml
env:
  output: .isolenv/{task}/.env
services:
  app:
    ports:
      APP_PORT:
        range: [3100, 3999]
    env:
      APP_URL: "http://localhost:${APP_PORT}"
commands:
  test: pnpm test
  dev:
    run: pnpm dev
    env:
      PORT: "${APP_PORT}"
"#
    }

    #[test]
    fn parses_minimal() {
        let cfg = parse(minimal()).unwrap();
        assert_eq!(cfg.version, 1);
        assert_eq!(cfg.project, "meet-agent");
        assert!(cfg.uses_docker());
        assert_eq!(
            cfg.services
                .get("app")
                .unwrap()
                .ports
                .get("APP_PORT")
                .unwrap()
                .range,
            (3100, 3999)
        );
        match cfg.commands.get("test").unwrap() {
            CommandSpec::Bare(s) => assert_eq!(s, "pnpm test"),
            _ => panic!(),
        }
    }

    #[test]
    fn rejects_unsupported_version() {
        let yaml = r#"
version: 2
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn accepts_config_without_compose_skips_docker() {
        let yaml = r#"
version: 1
project: x
env: {output: ".isolenv/{task}/.env"}
"#;
        let cfg = parse(yaml).unwrap();
        assert!(!cfg.uses_docker());
        assert!(cfg.compose.is_none());
    }

    #[test]
    fn rejects_legacy_mode_field() {
        // After dropping mode, leftover `mode:` from older configs should
        // produce a clear "unknown field" error from serde.
        let yaml = r#"
version: 1
project: x
mode: host-app
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
"#;
        let err = parse(yaml).unwrap_err();
        let chain = format!("{err:#}");
        assert!(
            chain.contains("mode"),
            "expected error chain to mention `mode`, got: {chain}"
        );
    }

    #[test]
    fn rejects_env_output_without_task_placeholder() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".env"}
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn rejects_inverted_port_range() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
services:
  s:
    ports:
      P:
        range: [9000, 8000]
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn rejects_duplicate_port_var() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
services:
  a:
    ports:
      P:
        range: [3000, 3100]
  b:
    ports:
      P:
        range: [4000, 4100]
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn rejects_command_with_run_and_parallel() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
commands:
  bad:
    run: pnpm test
    parallel: [a, b]
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn rejects_parallel_referring_unknown_sub() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
commands:
  dev:
    parallel: [does-not-exist]
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn rejects_unknown_top_level_field() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
typo_field: 1
"#;
        assert!(parse(yaml).is_err());
    }

    #[test]
    fn accepts_command_with_container() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
commands:
  migrate:
    container: backend
    run: pnpm prisma migrate dev
"#;
        let cfg = parse(yaml).unwrap();
        match cfg.commands.get("migrate").unwrap() {
            CommandSpec::Object(o) => {
                assert_eq!(o.container.as_deref(), Some("backend"));
                assert_eq!(o.run.as_deref(), Some("pnpm prisma migrate dev"));
            }
            _ => panic!("expected object form"),
        }
    }

    #[test]
    fn rejects_container_without_compose() {
        let yaml = r#"
version: 1
project: x
env: {output: ".isolenv/{task}/.env"}
commands:
  migrate:
    container: backend
    run: pnpm prisma migrate dev
"#;
        let err = parse(yaml).unwrap_err().to_string();
        assert!(err.contains("compose"), "got: {err}");
    }

    #[test]
    fn rejects_container_on_parallel_command() {
        let yaml = r#"
version: 1
project: x
compose: {file: a}
env: {output: ".isolenv/{task}/.env"}
commands:
  a: echo a
  b: echo b
  bad:
    container: backend
    parallel: [a, b]
"#;
        assert!(parse(yaml).is_err());
    }
}
