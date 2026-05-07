/// Sanitize a task identifier for use in file paths and Docker resource names.
///
/// Rules (per spec §14):
/// - lowercase
/// - spaces and slashes (and other whitespace) → '-'
/// - keep only [a-z0-9_-]
/// - collapse repeated hyphens
/// - trim leading/trailing hyphens
pub fn task_id(s: &str) -> String {
    let mut buf = String::new();
    for ch in s.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            buf.push(c);
        } else if c == '/' || c == '\\' || c.is_whitespace() {
            buf.push('-');
        }
        // anything else: drop
    }
    let mut collapsed = String::new();
    let mut prev = '\0';
    for c in buf.chars() {
        if c == '-' && prev == '-' {
            continue;
        }
        collapsed.push(c);
        prev = c;
    }
    collapsed.trim_matches('-').to_string()
}

/// Build the Docker Compose project name from project + task ids.
///
/// `project` is sanitized like a task id, then both project and task have their
/// hyphens replaced with underscores so the resulting name only contains
/// lowercase alphanumerics and underscores.
pub fn compose_project_name(project: &str, task: &str) -> String {
    let p = task_id(project).replace('-', "_");
    let t = task_id(task).replace('-', "_");
    format!("isolenv_{p}_{t}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercases_and_replaces_separators() {
        assert_eq!(task_id("GitHub Issue #123"), "github-issue-123");
        assert_eq!(task_id("feature/auth/login"), "feature-auth-login");
    }

    #[test]
    fn collapses_and_trims_hyphens() {
        assert_eq!(task_id("--foo--bar--"), "foo-bar");
        assert_eq!(task_id("a   b"), "a-b");
    }

    #[test]
    fn keeps_underscores() {
        assert_eq!(task_id("foo_bar"), "foo_bar");
    }

    #[test]
    fn idempotent() {
        let once = task_id("Issue #42");
        assert_eq!(task_id(&once), once);
    }

    #[test]
    fn compose_project_name_uses_underscores() {
        assert_eq!(
            compose_project_name("meet-agent", "issue-123"),
            "isolenv_meet_agent_issue_123"
        );
    }
}
