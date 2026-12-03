//! `controlled` binary entry point.

use clap::Parser;
use controlled_cli::cli::Cli;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = controlled_cli::commands::run(cli).await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
