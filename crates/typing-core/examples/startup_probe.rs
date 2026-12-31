use std::time::Instant;
use typing_core::*;
fn main() {
    for language in Language::ALL {
        let spec = SessionSpec {
            mode: TestMode::Time { seconds: 3600 },
            language,
            seed: 42,
            ..Default::default()
        };
        let started = Instant::now();
        let text = prepare_text(&spec, None).unwrap();
        let generated = started.elapsed();
        let bytes = text.len();
        let words = text.split_whitespace().count();
        let engine = Engine::new(spec, text).unwrap();
        println!(
            "language={} seconds=3600 words={} bytes={} generate_us={} total_startup_us={} cursor={}",
            language.code(),
            words,
            bytes,
            generated.as_micros(),
            started.elapsed().as_micros(),
            engine.cursor()
        );
    }
}
