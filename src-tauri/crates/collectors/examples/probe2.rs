//! `cargo run -p mp-collectors --example probe2`: startup items + process sample timing.
use mp_collectors::Collector;
use std::time::Instant;

fn main() {
    let t = Instant::now();
    let items = mp_collectors::startup::list();
    println!("startup items: {} in {:?}", items.len(), t.elapsed());
    for i in items.iter().filter(|i| !i.microsoft) {
        println!("  [{}] {:<40} {:<32} {}", if i.enabled == Some(true) { "on " } else { "off" }, i.name, i.location, i.command.chars().take(70).collect::<String>());
    }
    println!("  (+{} Microsoft items)", items.iter().filter(|i| i.microsoft).count());

    let mut c = mp_collectors::process::ProcessCollector::new();
    let t = Instant::now();
    c.sample().unwrap();
    println!("process sample #1 (cold, handle lookups): {:?}", t.elapsed());
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let t = Instant::now();
    let s = c.sample().unwrap();
    println!("process sample #2 (warm): {:?}", t.elapsed());
    let rows = s.data["processes"]["value"].as_array().unwrap();
    let prot = rows.iter().filter(|r| !r["protectedReason"].is_null()).count();
    let win = rows.iter().filter(|r| r["hasWindow"] == true).count();
    let denied = rows.iter().filter(|r| r["accessDenied"] == true).count();
    println!("{} processes, {} protected, {} with windows, {} access denied; user {:?}", rows.len(), prot, win, denied, s.data["currentUser"]);
    let mut top: Vec<_> = rows.iter().filter_map(|r| Some((r["cpu"].as_f64()?, r["name"].as_str()?.to_string()))).collect();
    top.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    println!("top cpu: {:?}", &top[..5.min(top.len())]);
}
