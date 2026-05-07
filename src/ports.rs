use anyhow::{Context, Result, anyhow};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::Path;

#[derive(Debug, Serialize, Deserialize)]
pub struct LockFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub ports: BTreeMap<u16, PortHolder>,
}

impl Default for LockFile {
    fn default() -> Self {
        Self {
            version: default_version(),
            ports: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PortHolder {
    pub task: String,
    pub var: String,
}

fn default_version() -> u32 {
    1
}

/// RAII guard that holds an exclusive OS-level advisory lock on the lock file
/// for the duration of port allocation.
pub struct LockGuard {
    file: File,
}

impl LockGuard {
    pub fn acquire(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("failed to create parent directory for {}", path.display())
            })?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("failed to open {} for locking", path.display()))?;
        file.lock_exclusive()
            .with_context(|| format!("failed to acquire exclusive lock on {}", path.display()))?;
        Ok(LockGuard { file })
    }

    pub fn read(&mut self) -> Result<LockFile> {
        self.file.seek(SeekFrom::Start(0))?;
        let mut s = String::new();
        self.file.read_to_string(&mut s)?;
        if s.trim().is_empty() {
            return Ok(LockFile::default());
        }
        serde_json::from_str(&s).context("failed to parse lock.json")
    }

    pub fn write(&mut self, lock: &LockFile) -> Result<()> {
        let s = serde_json::to_string_pretty(lock)?;
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(s.as_bytes())?;
        self.file.write_all(b"\n")?;
        self.file.sync_all()?;
        Ok(())
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

/// Probe whether a port is currently free by attempting to bind it on
/// 127.0.0.1. The TcpListener is dropped immediately after, releasing the
/// port. There is an inherent TOCTOU race between the probe and the actual
/// service starting on it; the lock file accounts for cross-isolenv
/// coordination but not for unrelated processes.
pub fn is_port_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Allocate a port for `(task, var_name)` within `range`, recording the
/// reservation in `lock`. If `task` already holds a port for the same `var`
/// within `range`, that existing port is returned (idempotent re-allocation).
pub fn allocate(lock: &mut LockFile, task: &str, var_name: &str, range: (u16, u16)) -> Result<u16> {
    for (port, holder) in lock.ports.iter() {
        if holder.task == task && holder.var == var_name && *port >= range.0 && *port <= range.1 {
            return Ok(*port);
        }
    }
    for p in range.0..=range.1 {
        if lock.ports.contains_key(&p) {
            continue;
        }
        if !is_port_free(p) {
            continue;
        }
        lock.ports.insert(
            p,
            PortHolder {
                task: task.to_string(),
                var: var_name.to_string(),
            },
        );
        return Ok(p);
    }
    Err(anyhow!(
        "No available port for {var_name} in range {}-{}",
        range.0,
        range.1
    ))
}

/// Release all reservations held by `task`.
pub fn release_task(lock: &mut LockFile, task: &str) {
    lock.ports.retain(|_, h| h.task != task);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_picks_first_free_in_range() {
        let mut lock = LockFile::default();
        // Use a high range likely to be free.
        let p = allocate(&mut lock, "t1", "FOO", (53000, 53050)).unwrap();
        assert!(lock.ports.contains_key(&p));
        assert_eq!(lock.ports[&p].task, "t1");
        assert_eq!(lock.ports[&p].var, "FOO");
    }

    #[test]
    fn allocate_is_idempotent_for_same_task_and_var() {
        let mut lock = LockFile::default();
        let a = allocate(&mut lock, "t1", "FOO", (53100, 53150)).unwrap();
        let b = allocate(&mut lock, "t1", "FOO", (53100, 53150)).unwrap();
        assert_eq!(a, b);
        assert_eq!(lock.ports.len(), 1);
    }

    #[test]
    fn allocate_returns_distinct_ports_for_distinct_tasks() {
        let mut lock = LockFile::default();
        let a = allocate(&mut lock, "t1", "FOO", (53200, 53250)).unwrap();
        let b = allocate(&mut lock, "t2", "FOO", (53200, 53250)).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn release_removes_only_target_task() {
        let mut lock = LockFile::default();
        let _ = allocate(&mut lock, "t1", "FOO", (53300, 53350)).unwrap();
        let _ = allocate(&mut lock, "t2", "BAR", (53300, 53350)).unwrap();
        release_task(&mut lock, "t1");
        assert!(lock.ports.values().all(|h| h.task == "t2"));
    }

    #[test]
    fn lockfile_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock.json");
        {
            let mut g = LockGuard::acquire(&path).unwrap();
            let mut lock = g.read().unwrap();
            lock.ports.insert(
                4242,
                PortHolder {
                    task: "x".into(),
                    var: "Y".into(),
                },
            );
            g.write(&lock).unwrap();
        }
        {
            let mut g = LockGuard::acquire(&path).unwrap();
            let lock = g.read().unwrap();
            assert_eq!(lock.ports.len(), 1);
            assert_eq!(lock.ports[&4242].task, "x");
        }
    }
}
