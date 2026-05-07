use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::config::Guards;

/// Block execution if any forbidden env file exists in the working directory.
/// Returns the first offender as part of the error message.
pub fn check_forbidden_env_files(guards: &Guards) -> Result<()> {
    for p in &guards.forbid_env_files {
        let path = PathBuf::from(p);
        if path.exists() {
            bail!(
                "Blocked: forbidden env file exists: {}\n\
                 This may cause the app to connect to a non-isolated database.\n\
                 Remove or rename it before running isolenv exec/run.",
                path.display()
            );
        }
    }
    Ok(())
}

/// Block execution if any of the supplied env values contains a forbidden
/// host pattern (case-sensitive substring match). The first offending pair is
/// reported.
pub fn check_forbidden_host_patterns(
    guards: &Guards,
    vars: &BTreeMap<String, String>,
) -> Result<()> {
    for pat in &guards.forbid_host_patterns {
        if pat.is_empty() {
            continue;
        }
        for (k, v) in vars {
            if v.contains(pat) {
                bail!("Blocked: {k} contains forbidden pattern \"{pat}\"\n  value: {v}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_pattern_blocks_when_match() {
        let guards = Guards {
            forbid_env_files: vec![],
            forbid_host_patterns: vec!["rds.amazonaws.com".into(), "production".into()],
            require_compose_project_name: true,
        };
        let mut vars = BTreeMap::new();
        vars.insert(
            "DATABASE_URL".into(),
            "mysql://x.rds.amazonaws.com/db".into(),
        );
        let err = check_forbidden_host_patterns(&guards, &vars).unwrap_err();
        assert!(err.to_string().contains("rds.amazonaws.com"));
        assert!(err.to_string().contains("DATABASE_URL"));
    }

    #[test]
    fn host_pattern_passes_when_no_match() {
        let guards = Guards {
            forbid_env_files: vec![],
            forbid_host_patterns: vec!["production".into()],
            require_compose_project_name: true,
        };
        let mut vars = BTreeMap::new();
        vars.insert("DATABASE_URL".into(), "mysql://127.0.0.1:33124/app".into());
        check_forbidden_host_patterns(&guards, &vars).unwrap();
    }

    #[test]
    fn env_file_check_blocks_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = std::env::current_dir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        std::fs::write(".env.local", "DB=production").unwrap();
        let guards = Guards {
            forbid_env_files: vec![".env.local".into()],
            forbid_host_patterns: vec![],
            require_compose_project_name: true,
        };
        let res = check_forbidden_env_files(&guards);
        std::env::set_current_dir(cwd).unwrap();
        assert!(res.is_err());
    }
}
