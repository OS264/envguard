//! `envguard` — a fast linter and validator for `.env` files.

mod checker;
mod report;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "envguard",
    version,
    about = "Fast .env linter and validator",
    long_about = "Compare a .env file against .env.example (or validate a single .env file) and catch common configuration bugs before deployment."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate a .env file against .env.example (or a single .env file).
    Check {
        /// Path to the environment file to validate.
        #[arg(long, default_value = ".env")]
        env: PathBuf,
        /// Path to the example/template file to compare against.
        /// When omitted, `.env.example` is used if it exists.
        #[arg(long)]
        example: Option<PathBuf>,
        /// Treat warnings as failures (exit code 1).
        #[arg(long)]
        strict: bool,
        /// Emit machine-readable JSON instead of a human summary.
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Check {
            env,
            example,
            strict,
            json,
        } => run_check(env, example, strict, json),
    }
}

fn run_check(env: PathBuf, example: Option<PathBuf>, strict: bool, json: bool) -> ExitCode {
    // Fall back to `.env.example` only when the user did not pass `--example`
    // and the conventional file is present.
    let example = match example {
        Some(path) => Some(path),
        None => {
            let default = PathBuf::from(".env.example");
            default.exists().then_some(default)
        }
    };

    let report = match checker::check(&env, example.as_deref()) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("envguard: error: {error}");
            return ExitCode::from(2);
        }
    };

    if json {
        println!("{}", report::render_json(&report));
    } else {
        print!("{}", report::render_human(&report));
    }

    let failed = report.has_errors() || (strict && report.warnings > 0);
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
