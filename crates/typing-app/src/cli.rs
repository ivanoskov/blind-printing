use clap::{Parser, Subcommand};
use std::path::PathBuf;
#[derive(Parser, Debug)]
#[command(
    name = "typing",
    version,
    about = "Offline terminal touch-typing trainer"
)]
pub struct Cli {
    /// Directory for profiles, database and diagnostics; never based on profile name.
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub profile: Option<String>,
    #[arg(long,global=true,value_parser=["en","ru","fr","de","es"])]
    pub ui_language: Option<String>,
    #[arg(long,global=true,value_parser=["en","ru","fr","de","es"])]
    pub language: Option<String>,
    #[arg(long,global=true,value_parser=["qwerty","jcuken","azerty","qwertz"])]
    pub layout: Option<String>,
    #[arg(long, global = true)]
    pub duration: Option<u64>,
    #[arg(long, global = true)]
    pub words: Option<usize>,
    #[arg(long, global = true)]
    pub no_backtracking: bool,
    #[arg(long, global = true)]
    pub no_final_space: bool,
    /// Record full target and typed actions for deterministic replay; contains private text.
    #[arg(long, global = true)]
    pub record: Option<PathBuf>,
    #[arg(
        long,
        global = true,
        default_value = "typing_app=info",
        env = "TYPING_LOG"
    )]
    pub log_filter: String,
    #[arg(long, hide = true)]
    pub panic_after_frames: Option<u64>,
    #[command(subcommand)]
    pub command: Option<Command>,
}
#[derive(Subcommand, Debug)]
pub enum Command {
    /// Inspect database, paths, capabilities and build information without raw mode.
    Doctor,
    /// Validate and deterministically replay a recorded session.
    Replay {
        path: PathBuf,
    },
    /// Run a deterministic text scenario headlessly and print exact metrics.
    Scenario {
        #[arg(long, default_value = "hello world")]
        text: String,
        #[arg(long)]
        input: Option<String>,
        #[arg(long, default_value_t = 100000)]
        interval_us: u64,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// JSON array of core TimedAction objects overrides --input.
        #[arg(long)]
        actions: Option<PathBuf>,
        #[arg(long)]
        timed: Option<u32>,
    },
    /// Measure actual reducer throughput and layout rendering on this machine.
    Benchmark {
        #[arg(long, default_value_t = 1000)]
        iterations: u32,
    },
    Export {
        path: PathBuf,
    },
    /// Create a consistent full SQLite backup, including archives larger than JSON limit.
    Backup {
        path: PathBuf,
    },
    Import {
        path: PathBuf,
    },
    /// Read terminal key events until Escape, printing protocol details after restore.
    InputDiagnostic,
    DumpLayout {
        #[arg(long, default_value_t = 80)]
        width: u16,
        #[arg(long, default_value_t = 24)]
        height: u16,
    },
}
