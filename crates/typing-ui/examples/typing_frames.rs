//! Reproducible render benchmark; TestBackend excludes terminal transport/compositor latency.
use ratatui::{Terminal, backend::TestBackend};
use std::{hint::black_box, time::Instant};
use typing_ui::{AppModel, Mark, SessionView, Ui};
fn main() {
    for (width, height) in [(80, 24), (120, 40)] {
        for tape in [false, true] {
            let mut model = AppModel::default();
            model.settings.tape = tape;
            model.profile = "Benchmark".into();
            model.session = Some(SessionView {
                target: "a ".repeat(50_000),
                target_id: 1,
                current_index: 50_000,
                marks_start: 48_000,
                marks: vec![Mark::Correct; 4_000],
                correct_wpm: 80.0,
                accuracy: 99.0,
                ..SessionView::default()
            });
            let mut ui = Ui::default();
            ui.show_training();
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let begin = Instant::now();
            terminal.draw(|f| ui.render(f, black_box(&model))).unwrap();
            let preparation = begin.elapsed();
            let mut durations = Vec::with_capacity(1000);
            for i in 0..1000 {
                let view = model.session.as_mut().unwrap();
                view.current_index = 50_000 + i % 1000;
                model.animation_tick = i as u64;
                let begin = Instant::now();
                terminal.draw(|f| ui.render(f, black_box(&model))).unwrap();
                durations.push(begin.elapsed().as_nanos());
                black_box(terminal.backend());
            }
            durations.sort_unstable();
            let average = durations.iter().sum::<u128>() / durations.len() as u128;
            println!(
                "platform={} arch={} backend=TestBackend target_graphemes=100000 viewport={}x{} mode={} preparation_ns={} steady_frames=1000 avg_ns={} p95_ns={} p99_ns={}",
                std::env::consts::OS,
                std::env::consts::ARCH,
                width,
                height,
                if tape { "tape" } else { "rows" },
                preparation.as_nanos(),
                average,
                durations[949],
                durations[989]
            );
        }
    }
}
