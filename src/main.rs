//! `film`: replay a git history as a film of the codebase's structure.

mod bridge;
mod film;
mod git;
mod serve;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "film",
    about = "A film of a codebase's layer x domain structure"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Replay a repository's history into a film JSON.
    Build {
        /// Repository (or any directory inside it).
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Revision walked with `--first-parent`.
        #[arg(long, default_value = "HEAD")]
        rev: String,
        /// Number of frames; 0 analyses every commit. Default 240.
        #[arg(long, default_value_t = 240)]
        max_frames: usize,
        /// Output JSON.
        #[arg(short, long, default_value = "film.json")]
        out: PathBuf,
        /// Parse every file of every frame (no per-blob fragment cache).
        #[arg(long)]
        no_cache: bool,
        /// Rules TOML (Structure's `.structure/rules.toml` format).
        #[arg(long)]
        rules: Option<PathBuf>,
    },
    /// Serve the player and a film JSON on localhost.
    Serve {
        /// Film JSON produced by `film build`.
        #[arg(default_value = "film.json")]
        film: PathBuf,
        #[arg(long, default_value_t = 4310)]
        port: u16,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Build {
            path,
            rev,
            max_frames,
            out,
            no_cache,
            rules,
        } => {
            let options = film::Options {
                repo: path,
                rev,
                max_frames,
                cache: !no_cache,
                rules,
            };
            let built = film::build(&options)?;
            film::write(&built, &out)?;
            let bytes = std::fs::metadata(&out).map(|m| m.len()).unwrap_or_default();
            println!(
                "{} frames, {} cells in {} domains -> {} ({:.1} MB)",
                built.frames.len(),
                built.cells.len(),
                built.domains.len(),
                out.display(),
                bytes as f64 / (1024.0 * 1024.0),
            );
            println!("play it: film serve {}", out.display());
            Ok(())
        }
        Command::Serve { film, port } => {
            serve::serve(&film, port).with_context(|| format!("serving {}", film.display()))
        }
    }
}
