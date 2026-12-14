// AI 自动化 daemon：CLI 入口 + axum HTTP + Scheduler
mod api;
mod assets;
mod cli;
mod daemon;
mod engine;
mod executor;
mod fsutil;
mod instance;
mod io;
mod live_output;
mod lock;
mod process;
mod repo;
mod retry;
mod scripts;
mod service;
mod settings;
mod util;

use clap::Parser;

fn main() {
    let cli = cli::Cli::parse();
    if let Err(e) = cli::run(cli.global, cli.command) {
        eprintln!("{}", e.render());
        std::process::exit(e.code);
    }
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
