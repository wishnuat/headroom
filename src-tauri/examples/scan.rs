//! Read-only scan of this machine: prints what Headroom would offer. Nothing is modified.
//!   cargo run --release --example scan [goal-GB]

use headroom_lib::detect::{run_all, ScanOpts};
use headroom_lib::model::{Env, GB};
use headroom_lib::planner;
use headroom_lib::util::{disk_space, fmt_gb};
use std::time::Instant;

fn main() {
    let env = Env::current();
    let t0 = Instant::now();
    let findings = run_all(&env, &ScanOpts::default(), &|label| eprintln!("  done: {label} ({:.1} s)", t0.elapsed().as_secs_f32()));
    let (free, total) = disk_space(&env.system_drive).unwrap_or((0, 0));
    println!("\n{}  free {} of {}   (scan {:.1} s)\n", env.system_drive.display(), fmt_gb(free), fmt_gb(total), t0.elapsed().as_secs_f32());
    for f in &findings {
        println!(
            "{:<7} {:>8}{} {:<44} {} item(s){}",
            format!("{:?}", f.risk),
            fmt_gb(f.bytes),
            if f.estimated { "~" } else { " " },
            f.title,
            f.items.len(),
            if f.auto { "" } else { "  [manual only]" }
        );
    }
    if let Some(goal) = std::env::args().nth(1).and_then(|s| s.parse::<u64>().ok()) {
        let sel = planner::plan(&findings, Some(goal * GB));
        println!("\nPlan for {goal} GB → expected {}: {:?}", fmt_gb(planner::expected(&findings, &sel)), sel);
    }
}
