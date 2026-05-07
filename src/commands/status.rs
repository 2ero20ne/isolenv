use anyhow::Result;
use std::path::Path;
use std::process::ExitCode;

use crate::{paths, state};

pub fn run() -> Result<ExitCode> {
    let dir = Path::new(paths::ISOLENV_DIR);
    if !dir.exists() {
        println!("(no tasks)");
        return Ok(ExitCode::SUCCESS);
    }
    let mut entries: Vec<state::State> = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let state_path = entry.path().join("state.json");
        if !state_path.exists() {
            continue;
        }
        let read_result = state::read(&state_path);
        if let Ok(st) = read_result {
            entries.push(st);
        }
    }
    if entries.is_empty() {
        println!("(no tasks)");
        return Ok(ExitCode::SUCCESS);
    }
    entries.sort_by(|a, b| a.task.cmp(&b.task));

    let mut rows: Vec<Vec<String>> = vec![vec![
        "TASK".into(),
        "STATUS".into(),
        "COMPOSE PROJECT".into(),
        "PORTS".into(),
    ]];
    for e in &entries {
        let ports = e
            .ports
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(",");
        rows.push(vec![
            e.task.clone(),
            e.status.clone(),
            e.compose_project_name.clone(),
            ports,
        ]);
    }
    let cols = rows[0].len();
    let mut widths = vec![0usize; cols];
    for row in &rows {
        for (i, c) in row.iter().enumerate() {
            widths[i] = widths[i].max(c.len());
        }
    }
    for (i, row) in rows.iter().enumerate() {
        for (j, c) in row.iter().enumerate() {
            if j + 1 == cols {
                print!("{c}");
            } else {
                print!("{:<width$}  ", c, width = widths[j]);
            }
        }
        println!();
        if i == 0 {
            for (j, w) in widths.iter().enumerate() {
                if j + 1 == cols {
                    print!("{:-<width$}", "", width = *w);
                } else {
                    print!("{:-<width$}  ", "", width = *w);
                }
            }
            println!();
        }
    }
    Ok(ExitCode::SUCCESS)
}
