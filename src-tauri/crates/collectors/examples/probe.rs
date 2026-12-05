//! Runs every collector twice on this machine and prints the results.
//! `cargo run -p mp-collectors --example probe [inventory]`

use mp_collectors::scheduler::{Intervals, Mode, Scheduler};
use std::time::{Duration, Instant};

fn main() {
    let mut s = Scheduler::new(mp_collectors::default_collectors());
    let caps = s.discover();
    println!("=== capabilities ({}) ===", caps.len());
    for c in &caps {
        println!("{:<28} {:<20?} {}  {}", c.id, c.status, c.source, c.note.clone().unwrap_or_default());
    }
    let iv = Intervals::default();
    s.tick(Instant::now(), Mode::Foreground, &iv);
    std::thread::sleep(Duration::from_millis(2100));
    let f = s.tick(Instant::now(), Mode::Foreground, &iv).expect("frame");
    println!("=== frame ===\n{}", serde_json::to_string_pretty(&f).unwrap());
    println!("=== metrics ===");
    for (k, v) in &f.metrics {
        println!("{k} = {v:.2}");
    }
    if std::env::args().any(|a| a == "inventory") {
        let t = Instant::now();
        let inv = mp_collectors::inventory::collect();
        println!("=== inventory ({:?}) ===\n{}", t.elapsed(), serde_json::to_string_pretty(&inv).unwrap());
    }
}
