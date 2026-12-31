//! Run with cargo run -p typing-core --release --example benchmark.
use std::time::Instant;
use typing_core::*;
fn main() {
    let iterations = 1000;
    let spec = SessionSpec {
        mode: TestMode::Words { count: 25 },
        seed: 17,
        ..Default::default()
    };
    let target = prepare_text(&spec, None).unwrap();
    let start = Instant::now();
    let mut attempts = 0;
    for _ in 0..iterations {
        let mut engine = Engine::new(spec.clone(), target.clone()).unwrap();
        for (i, ch) in target.chars().chain(std::iter::once(' ')).enumerate() {
            engine.apply(InputAction::Text(ch.to_string()), i as u64 * 100_000);
        }
        attempts += engine.result().unwrap().metrics.attempts;
    }
    let elapsed = start.elapsed();
    println!(
        "platform={} arch={} iterations={} attempts={} elapsed_us={} ns_per_attempt={:.1}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        iterations,
        attempts,
        elapsed.as_micros(),
        elapsed.as_nanos() as f64 / attempts as f64
    );
}
