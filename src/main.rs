//! Turns a text and pictures into an email, a PDF or Markdown. An agent runs this program, so every error says what to change.
mod build;
mod check;
mod config;
mod docx;
mod email;
mod fonts;
mod images;
mod import;
mod pdf;
mod text;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    version,
    about = "Turns a text and pictures into an email, a PDF or Markdown"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start a letter: read a .docx, .txt or .md file and write content.md and letter.json
    Import {
        text: PathBuf,
        /// Pictures that belong to the letter
        images: Vec<PathBuf>,
        /// The new folder for this letter
        #[arg(long)]
        job: PathBuf,
    },
    /// Make the files that letter.json asks for and check them
    Build { job: PathBuf },
}

fn main() {
    let result = match Cli::parse().command {
        Command::Import { text, images, job } => import::run(&text, &images, &job),
        Command::Build { job } => build::run(&job),
    };
    if let Err(error) = result {
        eprintln!("ERROR: {error:#}");
        std::process::exit(1);
    }
}
