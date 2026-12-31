use crate::{
    cli::{Cli, Command},
    runtime,
};
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use typing_core::{Engine, InputAction, Replay, SessionSpec, TestMode, TimedAction};
use typing_store::{Export, Store};
pub type AppResult<T> = Result<T, Box<dyn Error>>;
#[derive(Serialize, Deserialize)]
pub struct RecordedReplay {
    pub format_version: u32,
    pub app_version: String,
    pub platform: String,
    pub terminal: String,
    pub viewport: (u16, u16),
    pub replay: Replay,
}
pub fn data_dir(cli: &Cli) -> AppResult<PathBuf> {
    if let Some(p) = &cli.data_dir {
        return Ok(p.clone());
    }
    let dirs = directories::ProjectDirs::from("org", "typing", "typing")
        .ok_or("cannot determine data directory; use --data-dir")?;
    Ok(dirs.data_local_dir().to_path_buf())
}
pub fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
pub fn dispatch(cli: &Cli) -> AppResult<()> {
    let dir = data_dir(cli)?;
    match &cli.command {
        None => runtime::run(cli, &dir),
        Some(Command::Doctor) => {
            let store = Store::open(dir.join("typing.db"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"data_dir":dir,"database":store.path(),"schema":1,"profiles":store.profiles()?.len(),"terminal":std::env::var("TERM").unwrap_or_default(),"color_term":std::env::var("COLORTERM").unwrap_or_default(),"size":crossterm::terminal::size().ok(),"backend":"ratatui 0.30.2 / crossterm 0.29","offline":true,"limitations":["No physical-key/finger verification","Legacy terminal paste cannot always be identified","Font size is controlled by terminal","Local records only; no online ranking"]})
                )?
            );
            Ok(())
        }
        Some(Command::Replay { path }) => {
            let bytes = read_limited(path, typing_store::MAX_EXPORT_BYTES)?;
            let value: serde_json::Value = serde_json::from_slice(&bytes)?;
            let replay: Replay = if value.get("replay").is_some() {
                let record: RecordedReplay = serde_json::from_value(value)?;
                if record.format_version != 1 {
                    return Err("unsupported recording format".into());
                }
                record.replay
            } else {
                serde_json::from_value(value)?
            };
            println!("{}", serde_json::to_string_pretty(&replay.run()?)?);
            Ok(())
        }
        Some(Command::Scenario {
            text,
            input,
            interval_us,
            seed,
            actions,
            timed,
        }) => {
            let mut spec =
                runtime::spec_from_settings(&runtime::settings_with_cli(Default::default(), cli));
            spec.mode = timed
                .map(|seconds| TestMode::Time { seconds })
                .unwrap_or(TestMode::Text);
            spec.seed = *seed;
            let target = typing_core::normalize_custom_text(text)?;
            let events = if let Some(path) = actions {
                serde_json::from_slice(&read_limited(path, typing_store::MAX_EXPORT_BYTES)?)?
            } else {
                let input = input.clone().unwrap_or_else(|| {
                    if spec.rules.require_final_space {
                        format!("{target} ")
                    } else {
                        target.clone()
                    }
                });
                let mut events: Vec<TimedAction> = typing_core::graphemes(&input)
                    .into_iter()
                    .enumerate()
                    .map(|(i, text)| TimedAction {
                        at_us: i as u64 * interval_us,
                        action: InputAction::Text(text),
                    })
                    .collect();
                if let Some(seconds) = timed {
                    events.push(TimedAction {
                        at_us: (*seconds as u64 * 1_000_000)
                            .max(events.last().map(|e| e.at_us).unwrap_or(0)),
                        action: InputAction::Tick,
                    });
                }
                events
            };
            let replay = Replay {
                version: 1,
                spec,
                target,
                events,
            };
            let result = replay.run()?;
            if let Some(path) = &cli.record {
                typing_store::write_json_atomic(
                    path,
                    &RecordedReplay {
                        format_version: 1,
                        app_version: env!("CARGO_PKG_VERSION").into(),
                        platform: std::env::consts::OS.into(),
                        terminal: "headless".into(),
                        viewport: (80, 24),
                        replay,
                    },
                )?;
            }
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(())
        }
        Some(Command::Benchmark { iterations }) => {
            let n = (*iterations).clamp(1, 100000);
            let target = "hello world typing practice";
            let spec = SessionSpec {
                mode: TestMode::Text,
                rules: typing_core::SessionRules {
                    require_final_space: false,
                    ..Default::default()
                },
                ..Default::default()
            };
            let start = Instant::now();
            let mut actions = 0u64;
            for _ in 0..n {
                let mut e = Engine::new(spec.clone(), target.into())?;
                for (i, g) in typing_core::graphemes(target).iter().enumerate() {
                    std::hint::black_box(e.apply(InputAction::Text(g.clone()), i as u64 * 100000));
                    actions += 1;
                }
                std::hint::black_box(e.result());
            }
            let ns = start.elapsed().as_nanos();
            let model = typing_ui::AppModel::default();
            let mut ui = typing_ui::Ui::default();
            let start = Instant::now();
            let backend = ratatui::backend::TestBackend::new(80, 24);
            let mut term = ratatui::Terminal::new(backend)?;
            for _ in 0..n {
                term.draw(|f| ui.render(f, &model))?;
            }
            let render_ns = start.elapsed().as_nanos();
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"build":"benchmark current executable; release recommended","iterations":n,"reducer_actions":actions,"reducer_total_ns":ns,"reducer_ns_per_action":ns as f64/actions as f64,"render_80x24_total_ns":render_ns,"render_ns_per_frame":render_ns as f64/n as f64,"renderer":"TestBackend; excludes terminal transport/pixel latency"})
                )?
            );
            Ok(())
        }
        Some(Command::Export { path }) => {
            let store = Store::open(dir.join("typing.db"))?;
            typing_store::write_json_atomic(path, &store.export()?)?;
            println!("Exported {}", path.display());
            Ok(())
        }
        Some(Command::Backup { path }) => {
            let store = Store::open(dir.join("typing.db"))?;
            store.backup(path)?;
            println!("Backup written {}", path.display());
            Ok(())
        }
        Some(Command::Import { path }) => {
            let data: Export =
                serde_json::from_slice(&read_limited(path, typing_store::MAX_EXPORT_BYTES)?)?;
            let mut store = Store::open(dir.join("typing.db"))?;
            store.backup(dir.join("before-import.db"))?;
            let (p, s) = store.import(&data)?;
            println!("Imported {p} profiles and {s} sessions");
            Ok(())
        }
        Some(Command::InputDiagnostic) => runtime::input_diagnostic(),
        Some(Command::DumpLayout { width, height }) => {
            let mut ui = typing_ui::Ui::default();
            println!(
                "{}",
                ui.dump_layout(*width, *height, &typing_ui::AppModel::default())
            );
            Ok(())
        }
    }
}
pub fn read_limited(path: &Path, max: u64) -> AppResult<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > max {
        return Err(format!("file exceeds {max} bytes").into());
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err("file too large".into());
    }
    Ok(bytes)
}
