//! Bot tests for BentoBox-rs. Each scenario is a short script for one or more bots, run
//! against a real server. A scenario fails by panicking. Start with `./run.sh`.

// Helpers are kept although no scenario uses some of them yet.
#[allow(dead_code)]
mod bot;
mod scenarios;

use std::time::Duration;

/// How long one scenario may take.
const LIMIT: Duration = Duration::from_secs(90);

#[tokio::main]
async fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let failed = tokio::task::LocalSet::new()
        .run_until(async {
            let mut failed = Vec::new();
            let mut ran = 0;
            for (name, scenario) in scenarios::all() {
                if !wanted.is_empty() && !wanted.iter().any(|part| name.contains(part.as_str())) {
                    continue;
                }
                println!("\n=== {name}");
                ran += 1;
                let run = tokio::task::spawn_local(scenario());
                let outcome = match tokio::time::timeout(LIMIT, run).await {
                    Ok(Ok(())) => None,
                    Ok(Err(_)) => Some("failed"),
                    Err(_) => Some("took too long"),
                };
                match outcome {
                    None => println!("PASS {name}"),
                    Some(why) => {
                        println!("FAIL {name}: {why}");
                        failed.push(name);
                    }
                }
            }
            println!("\n{} of {ran} scenarios passed", ran - failed.len());
            failed
        })
        .await;
    if !failed.is_empty() {
        println!("Failed: {}", failed.join(", "));
    }
    std::process::exit(i32::from(!failed.is_empty()));
}
