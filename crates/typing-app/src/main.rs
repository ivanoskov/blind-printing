mod cli;
mod diagnostics;
mod runtime;
use clap::Parser;
use std::io::Write;
fn main() {
    let cli = cli::Cli::parse();
    if let Err(e) = diagnostics::dispatch(&cli) {
        let _ = writeln!(std::io::stderr(), "typing: {e}");
        std::process::exit(1);
    }
}
