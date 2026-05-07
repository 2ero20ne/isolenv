use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use crate::config::Config;

/// Apply env to `cmd` per the spec's resolution order:
///   1. inherited (allowlist or full process env)
///   2. generated task env (`env_vars`)
///   3. command-specific env (`extra`)
///
/// Later layers override earlier ones.
pub fn apply_env(
    cmd: &mut Command,
    cfg: &Config,
    env_vars: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
) {
    cmd.env_clear();
    if let Some(allow) = cfg.env.inherit.as_ref() {
        for k in allow {
            if let Ok(v) = std::env::var(k) {
                cmd.env(k, v);
            }
        }
    } else {
        for (k, v) in std::env::vars() {
            cmd.env(k, v);
        }
    }
    for (k, v) in env_vars {
        cmd.env(k, v);
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
}

/// Run a single command, inheriting stdio. Returns the child's exit code.
pub fn run_single(mut cmd: Command, label: &str) -> Result<i32> {
    let status = cmd
        .status()
        .with_context(|| format!("failed to spawn '{label}'"))?;
    Ok(status.code().unwrap_or(1))
}

/// Run several commands in parallel with prefixed line-buffered output.
/// When the first child exits, the rest are killed. Returns the exit code of
/// the first child to finish.
pub fn run_parallel(commands: Vec<(String, Command)>) -> Result<i32> {
    if commands.is_empty() {
        return Ok(0);
    }
    let should_stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<(String, i32)>();
    let mut wait_threads = Vec::new();
    let mut pipe_threads = Vec::new();

    for (name, mut cmd) in commands {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn '{name}'"))?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let prefix = format!("[{name}] ");
        let prefix_e = prefix.clone();
        pipe_threads.push(thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{prefix}{line}");
            }
        }));
        pipe_threads.push(thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("{prefix_e}{line}");
            }
        }));

        let tx_c = tx.clone();
        let name_c = name.clone();
        let stop_c = Arc::clone(&should_stop);
        wait_threads.push(thread::spawn(move || {
            loop {
                if stop_c.load(Ordering::SeqCst) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = tx_c.send((name_c, 130));
                    return;
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let _ = tx_c.send((name_c, status.code().unwrap_or(1)));
                        return;
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(80)),
                    Err(_) => {
                        let _ = tx_c.send((name_c, 1));
                        return;
                    }
                }
            }
        }));
    }
    drop(tx);

    let mut first_code: Option<i32> = None;
    for (name, code) in rx {
        eprintln!("[isolenv] '{name}' exited with code {code}");
        if first_code.is_none() {
            first_code = Some(code);
            should_stop.store(true, Ordering::SeqCst);
        }
    }
    for h in wait_threads {
        let _ = h.join();
    }
    for h in pipe_threads {
        let _ = h.join();
    }
    Ok(first_code.unwrap_or(0))
}
