use anyhow::Result;
use std::path::Path;
use std::process::ExitCode;

use crate::{compose, config};

pub fn run() -> Result<ExitCode> {
    let mut ok = true;

    // Load config first so we know whether Docker checks are required.
    let cfg_result = config::load_from_cwd();
    let needs_docker = cfg_result.as_ref().map(|c| c.uses_docker()).unwrap_or(true); // default to checking docker if config can't be loaded

    if needs_docker {
        match compose::check_docker_available() {
            Ok(_) => println!("[ok]   docker available"),
            Err(e) => {
                println!("[fail] docker: {e}");
                ok = false;
            }
        }
        match compose::check_compose_available() {
            Ok(_) => println!("[ok]   docker compose available"),
            Err(e) => {
                println!("[fail] docker compose: {e}");
                ok = false;
            }
        }
    } else {
        println!("[skip] docker checks (no `compose:` configured)");
    }

    match cfg_result {
        Ok(cfg) => {
            println!("[ok]   isolenv.yaml is valid");
            if let Some(compose_cfg) = cfg.compose.as_ref() {
                if compose_cfg.file.exists() {
                    println!("[ok]   compose file exists: {}", compose_cfg.file.display());
                } else {
                    println!(
                        "[fail] compose file not found: {}",
                        compose_cfg.file.display()
                    );
                    ok = false;
                }
            }
            // Validate `container:` references against an actually-configured compose
            // file is left to docker compose at runtime.
            for (svc, s) in &cfg.services {
                for (var, p) in &s.ports {
                    let size = p.range.1 as i32 - p.range.0 as i32 + 1;
                    if size < 1 {
                        println!("[fail] services.{svc}.ports.{var}: empty range");
                        ok = false;
                    } else if size < 5 {
                        println!(
                            "[warn] services.{svc}.ports.{var}: very small range ({size} ports)"
                        );
                    }
                }
            }
            for f in &cfg.guards.forbid_env_files {
                if Path::new(f).exists() {
                    println!("[fail] forbidden env file present: {f}");
                    ok = false;
                } else {
                    println!("[ok]   forbidden env file absent: {f}");
                }
            }
            if cfg.env.inherit.is_none() {
                println!(
                    "[warn] env.inherit is not set; the entire process env will be inherited (consider an allowlist)"
                );
            } else if let Some(allow) = &cfg.env.inherit {
                for k in allow {
                    if let Some(reason) = is_risky_inherit(k) {
                        println!(
                            "[warn] env.inherit includes '{k}' ({reason}); inheriting from the host can defeat task isolation"
                        );
                    }
                }
            }
            if !cfg.guards.require_compose_project_name {
                println!(
                    "[warn] guards.requireComposeProjectName is false; isolenv always sets COMPOSE_PROJECT_NAME, but disabling the guard is discouraged"
                );
            }
        }
        Err(e) => {
            println!("[fail] isolenv.yaml: {e:#}");
            ok = false;
        }
    }

    if ok {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::from(1))
    }
}

/// Return a short reason if an `env.inherit` entry is suspicious — i.e. would
/// likely break per-task isolation if leaked from the host. The check is
/// either an exact name match or a prefix match (entries ending in `_`).
fn is_risky_inherit(name: &str) -> Option<&'static str> {
    const PATTERNS: &[(&str, &str)] = &[
        ("DATABASE_URL", "may point at a non-isolated DB"),
        ("DATABASE_PASSWORD", "may leak production credentials"),
        ("DB_URL", "may point at a non-isolated DB"),
        ("DB_PASSWORD", "may leak production credentials"),
        ("REDIS_URL", "may point at a non-isolated Redis"),
        ("REDIS_PASSWORD", "may leak production credentials"),
        ("MYSQL_", "MYSQL_* vars may leak DB credentials"),
        ("POSTGRES_", "POSTGRES_* vars may leak DB credentials"),
        ("MONGO_", "MONGO_* vars may leak DB credentials"),
        ("AWS_", "AWS_* may leak cloud credentials"),
        ("AZURE_", "AZURE_* may leak cloud credentials"),
        ("GOOGLE_", "GOOGLE_* may leak cloud credentials"),
        ("GCP_", "GCP_* may leak cloud credentials"),
        ("GITHUB_TOKEN", "GitHub token leaks into the task env"),
        ("NPM_TOKEN", "npm token leaks into the task env"),
        (
            "CARGO_REGISTRY_TOKEN",
            "registry token leaks into the task env",
        ),
        ("DOCKER_HOST", "may point at a non-local docker daemon"),
        ("KUBECONFIG", "may target a real cluster"),
    ];
    for (pat, reason) in PATTERNS {
        if name == *pat {
            return Some(reason);
        }
        if pat.ends_with('_') && name.starts_with(pat) {
            return Some(reason);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_exact_database_url() {
        assert!(is_risky_inherit("DATABASE_URL").is_some());
    }

    #[test]
    fn flags_prefix_aws() {
        assert!(is_risky_inherit("AWS_ACCESS_KEY_ID").is_some());
        assert!(is_risky_inherit("AWS_SECRET_ACCESS_KEY").is_some());
    }

    #[test]
    fn ignores_safe_vars() {
        for k in ["PATH", "HOME", "SHELL", "LANG", "PNPM_HOME", "NODE_OPTIONS"] {
            assert!(is_risky_inherit(k).is_none(), "{k} flagged as risky");
        }
    }

    #[test]
    fn does_not_flag_partial_matches() {
        // "AWSOME_PROJECT" should not match the AWS_ prefix pattern.
        assert!(is_risky_inherit("AWSOME_PROJECT").is_none());
    }
}
