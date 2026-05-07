//! End-to-end CLI tests. To stay portable (CI without Docker), every test
//! uses a config WITHOUT `compose:` so isolenv never invokes `docker compose`.
//!
//! Container-exec and wait probes that require Docker are covered by unit
//! tests and the manual smoke procedure documented in the README.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;

fn isolenv(cwd: &Path) -> Command {
    let mut cmd = Command::cargo_bin("isolenv").unwrap();
    cmd.current_dir(cwd);
    cmd
}

const NO_DOCKER_YAML: &str = r#"
version: 1
project: itest
env:
  output: .isolenv/{task}/.env
  inherit: [PATH, HOME, SHELL]
services:
  app:
    ports:
      APP_PORT:
        range: [42100, 42199]
    env:
      APP_URL: "http://localhost:${APP_PORT}"
commands:
  show: 'sh -c "echo APP_PORT=$APP_PORT URL=$APP_URL TASK=$ISOLENV_TASK"'
  args: 'sh -c "echo args=$@" --'
  test:bare: 'echo bare-ok'
  test:object:
    run: 'echo object-ok'
  test:parallel:
    parallel:
      - test:bare
      - test:object
guards:
  forbidEnvFiles:
    - .env.local
"#;

fn write_config(cwd: &Path, yaml: &str) {
    fs::write(cwd.join("isolenv.yaml"), yaml).unwrap();
}

#[test]
fn init_creates_skeleton_files() {
    let dir = tempfile::tempdir().unwrap();
    isolenv(dir.path()).arg("init").assert().success();
    assert!(dir.path().join("isolenv.yaml").exists());
    assert!(dir.path().join("docker-compose.isolenv.yml").exists());
    assert!(dir.path().join(".isolenv/.gitignore").exists());
}

#[test]
fn init_does_not_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("isolenv.yaml"), "marker").unwrap();
    isolenv(dir.path())
        .arg("init")
        .assert()
        .stderr(predicate::str::contains("isolenv.yaml already exists"));
    assert_eq!(
        fs::read_to_string(dir.path().join("isolenv.yaml")).unwrap(),
        "marker"
    );
}

#[test]
fn status_with_no_tasks() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path())
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("(no tasks)"));
}

#[test]
fn up_and_status_creates_state_without_docker() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path())
        .args(["up", "issue-1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Environment ready"))
        .stdout(predicate::str::contains("APP_PORT="));
    assert!(dir.path().join(".isolenv/issue-1/state.json").exists());
    assert!(dir.path().join(".isolenv/issue-1/.env").exists());
    assert!(dir.path().join(".isolenv/lock.json").exists());

    isolenv(dir.path())
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("issue-1"))
        .stdout(predicate::str::contains("running"));
}

#[test]
fn up_is_idempotent_for_same_task() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "x"]).assert().success();
    let env_first = fs::read_to_string(dir.path().join(".isolenv/x/.env")).unwrap();
    isolenv(dir.path()).args(["up", "x"]).assert().success();
    let env_second = fs::read_to_string(dir.path().join(".isolenv/x/.env")).unwrap();
    assert_eq!(
        env_first, env_second,
        "ports should be reused on idempotent up"
    );
}

#[test]
fn two_tasks_get_distinct_ports() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "a"]).assert().success();
    isolenv(dir.path()).args(["up", "b"]).assert().success();
    let env_a = fs::read_to_string(dir.path().join(".isolenv/a/.env")).unwrap();
    let env_b = fs::read_to_string(dir.path().join(".isolenv/b/.env")).unwrap();
    let port_a = env_a
        .lines()
        .find_map(|l| l.strip_prefix("APP_PORT="))
        .unwrap();
    let port_b = env_b
        .lines()
        .find_map(|l| l.strip_prefix("APP_PORT="))
        .unwrap();
    assert_ne!(port_a, port_b, "two tasks must not share a port");
}

#[test]
fn exec_injects_env_into_command() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["exec", "t", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("APP_PORT="))
        .stdout(predicate::str::contains("URL=http://localhost:"))
        .stdout(predicate::str::contains("TASK=t"));
}

#[test]
fn exec_forwards_extra_args() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
env:
  output: .isolenv/{task}/.env
services:
  app:
    ports:
      APP_PORT:
        range: [42200, 42299]
commands:
  echo: echo
"#;
    write_config(dir.path(), yaml);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["exec", "t", "echo", "--", "hello", "from", "extra"])
        .assert()
        .success()
        .stdout(predicate::str::contains("hello from extra"));
}

#[test]
fn forbidden_env_file_blocks_exec() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    fs::write(dir.path().join(".env.local"), "DB=production").unwrap();
    isolenv(dir.path())
        .args(["exec", "t", "show"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("forbidden env file"));
}

#[test]
fn forbidden_host_pattern_blocks_up_without_leaking_ports() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
env: {output: ".isolenv/{task}/.env"}
services:
  app:
    ports:
      APP_PORT:
        range: [42300, 42399]
    env:
      DATABASE_URL: "mysql://prod.rds.amazonaws.com/db"
guards:
  forbidHostPatterns:
    - rds.amazonaws.com
"#;
    write_config(dir.path(), yaml);
    isolenv(dir.path())
        .args(["up", "blocked"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("rds.amazonaws.com"));
    let lock = fs::read_to_string(dir.path().join(".isolenv/lock.json"))
        .unwrap_or_else(|_| "{\"version\":1,\"ports\":{}}".to_string());
    assert!(
        !lock.contains("blocked"),
        "lock.json must not retain entries for a task whose `up` failed in guards: {lock}"
    );
}

#[test]
fn legacy_mode_field_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = "version: 1\nproject: x\nmode: host-app\nenv:\n  output: .isolenv/{task}/.env\n";
    write_config(dir.path(), yaml);
    isolenv(dir.path())
        .arg("doctor")
        .assert()
        .failure()
        .stdout(predicate::str::contains("unknown field `mode`"));
}

#[test]
fn list_commands_shows_targets() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
compose:
  file: docker-compose.isolenv.yml
env: {output: ".isolenv/{task}/.env"}
commands:
  bare-host: pnpm test
  obj-host:
    run: pnpm dev
  in-container:
    container: backend
    run: pnpm migrate
  par:
    parallel:
      - bare-host
      - obj-host
"#;
    write_config(dir.path(), yaml);
    fs::write(
        dir.path().join("docker-compose.isolenv.yml"),
        "services: {}\n",
    )
    .unwrap();
    isolenv(dir.path())
        .arg("list-commands")
        .assert()
        .success()
        .stdout(predicate::str::contains("bare-host"))
        .stdout(predicate::str::contains("host"))
        .stdout(predicate::str::contains("container:backend"))
        .stdout(predicate::str::contains("parallel"));
}

#[test]
fn clean_one_releases_ports_and_removes_dir() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["clean", "t", "--yes"])
        .assert()
        .success();
    assert!(!dir.path().join(".isolenv/t").exists());
    let lock = fs::read_to_string(dir.path().join(".isolenv/lock.json")).unwrap();
    assert!(!lock.contains("\"task\": \"t\""));
}

#[test]
fn clean_without_yes_is_blocked() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["clean", "t"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--yes"));
    assert!(
        dir.path().join(".isolenv/t").exists(),
        "clean should not have run"
    );
}

#[test]
fn clean_all_cleans_every_task() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "a"]).assert().success();
    isolenv(dir.path()).args(["up", "b"]).assert().success();
    isolenv(dir.path()).args(["up", "c"]).assert().success();
    isolenv(dir.path())
        .args(["clean", "--all", "--yes"])
        .assert()
        .success();
    isolenv(dir.path())
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("(no tasks)"));
}

#[test]
fn clean_all_and_task_arg_are_mutually_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path())
        .args(["clean", "x", "--all", "--yes"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("mutually exclusive"));
}

#[test]
fn up_no_start_marks_state_prepared_and_skips_compose() {
    // No compose configured → --no-start is a no-op behaviorally, but state
    // is still "running" since there is no docker phase to skip. We verify
    // the flag is accepted and state is created.
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
compose:
  file: docker-compose.isolenv.yml
env: {output: ".isolenv/{task}/.env"}
services:
  app:
    ports:
      APP_PORT:
        range: [42400, 42499]
"#;
    write_config(dir.path(), yaml);
    fs::write(
        dir.path().join("docker-compose.isolenv.yml"),
        "services: {}\n",
    )
    .unwrap();
    isolenv(dir.path())
        .args(["up", "t", "--no-start"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--no-start"))
        .stdout(predicate::str::contains("Environment prepared"));
    let state = fs::read_to_string(dir.path().join(".isolenv/t/state.json")).unwrap();
    assert!(state.contains("\"status\": \"prepared\""), "got: {state}");
}

#[test]
fn run_blocks_on_forbidden_env_file() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    fs::write(dir.path().join(".env.local"), "X=1").unwrap();
    isolenv(dir.path())
        .args(["run", "t", "--", "echo", "hi"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("forbidden env file"));
}

#[test]
fn run_injects_env_into_arbitrary_command() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args([
            "run",
            "t",
            "--",
            "sh",
            "-c",
            "echo PORT=$APP_PORT TASK=$ISOLENV_TASK",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("TASK=t"))
        .stdout(predicate::str::contains("PORT="));
}

#[test]
fn down_marks_state_stopped() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path()).args(["down", "t"]).assert().success();
    let state = fs::read_to_string(dir.path().join(".isolenv/t/state.json")).unwrap();
    assert!(state.contains("\"status\": \"stopped\""));
}

#[test]
fn init_without_agents_does_not_write_agents_md() {
    let dir = tempfile::tempdir().unwrap();
    isolenv(dir.path()).arg("init").assert().success();
    assert!(!dir.path().join("AGENTS.md").exists());
    assert!(!dir.path().join("CLAUDE.md").exists());
}

#[test]
fn init_with_agents_writes_agents_and_claude_md() {
    let dir = tempfile::tempdir().unwrap();
    isolenv(dir.path())
        .args(["init", "--agents"])
        .assert()
        .success();
    let agents = fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
    let claude = fs::read_to_string(dir.path().join("CLAUDE.md")).unwrap();
    assert!(agents.contains("isolenv"));
    assert_eq!(agents, claude);
}

#[test]
fn init_with_agents_does_not_overwrite_existing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("AGENTS.md"), "USER MARKER").unwrap();
    isolenv(dir.path())
        .args(["init", "--agents"])
        .assert()
        .success()
        .stderr(predicate::str::contains("AGENTS.md already exists"))
        // The user must be told what to do next when their file is preserved.
        .stdout(predicate::str::contains("isolenv print-agents"));
    assert_eq!(
        fs::read_to_string(dir.path().join("AGENTS.md")).unwrap(),
        "USER MARKER"
    );
}

#[test]
fn print_agents_emits_canonical_snippet() {
    let dir = tempfile::tempdir().unwrap();
    isolenv(dir.path())
        .arg("print-agents")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Development environment (isolenv)",
        ))
        .stdout(predicate::str::contains("isolenv up"))
        .stdout(predicate::str::contains("forbidEnvFiles"));
}

#[test]
fn print_agents_output_matches_agents_md_generated_by_init() {
    // The two paths (file generated by `init --agents` and stdout from
    // `print-agents`) must be byte-identical so users can confidently
    // pipe one into the other.
    let dir1 = tempfile::tempdir().unwrap();
    isolenv(dir1.path())
        .args(["init", "--agents"])
        .assert()
        .success();
    let from_file = fs::read_to_string(dir1.path().join("AGENTS.md")).unwrap();

    let out = isolenv(tempfile::tempdir().unwrap().path())
        .arg("print-agents")
        .output()
        .unwrap();
    let from_stdout = String::from_utf8(out.stdout).unwrap();

    assert_eq!(
        from_file, from_stdout,
        "init --agents and print-agents must emit identical bytes"
    );
}

#[test]
fn missing_isolenv_yaml_error_suggests_init() {
    let dir = tempfile::tempdir().unwrap();
    isolenv(dir.path())
        .args(["up", "x"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("isolenv init"));
}

#[test]
fn print_env_outputs_kv_lines() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["print-env", "t"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ISOLENV_TASK=t"))
        .stdout(predicate::str::contains("APP_PORT="))
        .stdout(predicate::str::contains("APP_URL="));
}

#[test]
fn print_env_with_export_prefixes_lines() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path()).args(["up", "t"]).assert().success();
    isolenv(dir.path())
        .args(["print-env", "t", "--export"])
        .assert()
        .success()
        .stdout(predicate::str::contains("export ISOLENV_TASK=t"))
        .stdout(predicate::str::contains("export APP_PORT="));
}

#[test]
fn print_env_fails_for_unknown_task() {
    let dir = tempfile::tempdir().unwrap();
    write_config(dir.path(), NO_DOCKER_YAML);
    isolenv(dir.path())
        .args(["print-env", "never-up'd"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no state for task"));
}

#[test]
fn doctor_warns_about_risky_inherit() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
env:
  output: .isolenv/{task}/.env
  inherit:
    - PATH
    - DATABASE_URL
    - AWS_ACCESS_KEY_ID
"#;
    write_config(dir.path(), yaml);
    isolenv(dir.path())
        .arg("doctor")
        .assert()
        .stdout(predicate::str::contains("DATABASE_URL"))
        .stdout(predicate::str::contains("AWS_ACCESS_KEY_ID"))
        .stdout(predicate::str::contains("defeat task isolation"));
}

#[test]
fn container_command_without_compose_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let yaml = r#"
version: 1
project: itest
env: {output: ".isolenv/{task}/.env"}
commands:
  m:
    container: backend
    run: echo hi
"#;
    write_config(dir.path(), yaml);
    isolenv(dir.path())
        .arg("doctor")
        .assert()
        .failure()
        .stdout(predicate::str::contains("requires top-level 'compose:'"));
}
