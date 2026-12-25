//! Checks a database (DB-12), and repairs what can be repaired safely:
//!
//! ```sh
//! cargo run --release -p chess-db --example check -- path/to/Games.chessdb
//! cargo run --release -p chess-db --example check -- path/to/Games.chessdb --repair
//! ```
//!
//! Like the app, a check opens the database unless its files show damage
//! that opening would make worse: that tidies what a crash left and upgrades
//! an older format. The exit code is 0 without errors (warnings are fine),
//! 1 with some left, 2 if the check couldn't run.

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chess_db::{CheckReport, Database, DbError, Progress, Remedy, Severity, check_path, repair_path};

/// Prints a percentage as it changes.
struct Percent(Mutex<u64>);

impl Progress for Percent {
    fn report(&self, done: u64, total: u64) {
        let now = (done * 100).checked_div(total).unwrap_or(100);
        let mut last = self.0.lock().expect("percent lock");
        if *last != now {
            *last = now;
            eprint!("\r{now} %  ");
        }
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

fn print(report: &CheckReport) {
    if report.complete {
        println!(
            "{} games ({} marked as deleted), {} index positions compared{}, {} unused bytes",
            report.games,
            report.deleted,
            report.positions,
            if report.index_skipped { " (the database changed meanwhile)" } else { "" },
            report.unused_bytes
        );
    } else {
        println!("Only the files were checked: the games can't be before these are repaired.");
    }
    for f in &report.findings {
        let severity = if f.severity == Severity::Error { "ERROR" } else { "warning" };
        println!("\n{severity}: {}", f.what);
        match &f.remedy {
            Remedy::Repair(what) => println!("  --repair: {what}"),
            Remedy::Done(what) | Remedy::Manual(what) => println!("  {what}"),
        }
        for e in &f.examples {
            println!("  - {e}");
        }
        if f.examples.len() > 1 && f.count > f.examples.len() as u64 {
            println!("  - … {} in all", f.count);
        }
    }
    println!("\n{} errors, {} warnings", report.errors(), report.warnings());
}

fn run(path: &Path, repair: bool) -> Result<bool, DbError> {
    let mut open = |p: &Path| Ok(Arc::new(Mutex::new(Database::open(p)?)));
    let progress = Percent(Mutex::new(u64::MAX));
    let start = Instant::now();
    let report = if repair {
        let outcome = repair_path(path, &mut open, &progress)?;
        eprintln!("\r{:.1} s", start.elapsed().as_secs_f64());
        if outcome.changes.is_empty() {
            println!("Nothing was changed.");
        }
        for c in &outcome.changes {
            println!("Repaired: {}", c.what);
            for d in &c.details {
                println!("  - {d}");
            }
        }
        if let Some(why) = outcome.failed {
            println!("The repair stopped there: {why}");
            return Ok(false);
        }
        println!("\nAfter the repair:");
        outcome.report
    } else {
        let report = check_path(path, &mut open, &progress)?;
        eprintln!("\r{:.1} s", start.elapsed().as_secs_f64());
        Some(report)
    };
    Ok(report.is_some_and(|r| {
        print(&r);
        r.errors() == 0
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (flags, paths): (Vec<_>, Vec<_>) = args.iter().partition(|a| a.starts_with("--"));
    let ([path], true) = (paths.as_slice(), flags.iter().all(|f| *f == "--repair")) else {
        eprintln!("usage: check DATABASE.chessdb [--repair]");
        return ExitCode::from(2);
    };
    match run(Path::new(path), !flags.is_empty()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("\r{e}");
            ExitCode::from(2)
        }
    }
}
