use anyhow::Result;
use std::process::ExitCode;

use crate::config::{self, CommandObject, CommandSpec};

pub fn run() -> Result<ExitCode> {
    let cfg = config::load_from_cwd()?;
    if cfg.commands.is_empty() {
        println!("(no commands defined in isolenv.yaml)");
        return Ok(ExitCode::SUCCESS);
    }

    let mut rows: Vec<Vec<String>> = vec![vec!["NAME".into(), "TARGET".into(), "RUN".into()]];

    for (name, spec) in &cfg.commands {
        let (target, run_str) = match spec {
            CommandSpec::Bare(s) => ("host".to_string(), s.clone()),
            CommandSpec::Object(CommandObject {
                run: Some(r),
                container: Some(svc),
                ..
            }) => (format!("container:{svc}"), r.clone()),
            CommandSpec::Object(CommandObject {
                run: Some(r),
                container: None,
                ..
            }) => ("host".to_string(), r.clone()),
            CommandSpec::Object(CommandObject {
                parallel: Some(subs),
                ..
            }) => ("parallel".to_string(), format!("[{}]", subs.join(", "))),
            _ => ("?".to_string(), "(invalid)".to_string()),
        };
        rows.push(vec![name.clone(), target, run_str]);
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
