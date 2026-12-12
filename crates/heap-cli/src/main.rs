use std::process::ExitCode;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use clap::{Parser, error::ErrorKind};
use heap_cli::args::{Cli, OutputFormat};
use heap_cli::error::CliError;
use heap_cli::{app, output};

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    let requested_json = arguments
        .windows(2)
        .any(|pair| pair[0] == "--format" && pair[1] == "json")
        || arguments.iter().any(|arg| arg == "--format=json");
    let cli = match Cli::try_parse_from(&arguments) {
        Ok(cli) => cli,
        Err(error) => {
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            let format = if requested_json {
                OutputFormat::Json
            } else {
                OutputFormat::Table
            };
            let _ = output::failure(format, &CliError::invalid(error.to_string()));
            return ExitCode::from(2);
        }
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let handler = Arc::clone(&cancelled);
    if let Err(error) = ctrlc::set_handler(move || handler.store(true, Ordering::Relaxed)) {
        let error = CliError::new("SIGNAL_ERROR", error.to_string(), 1);
        let _ = output::failure(cli.format, &error);
        return ExitCode::from(1);
    }
    match app::run(&cli, &cancelled) {
        Ok(result) => {
            let (code, message, exit) = if result.incomplete {
                (
                    "QUERY_TRUNCATED",
                    "search budget reached; result is incomplete",
                    3,
                )
            } else {
                ("OK", "success", 0)
            };
            match output::success(cli.format, code, message, &result.data) {
                Ok(()) => ExitCode::from(exit),
                Err(error) => {
                    let _ = output::failure(cli.format, &error);
                    ExitCode::from(1)
                }
            }
        }
        Err(error) => {
            let error = if cancelled.load(Ordering::Relaxed) {
                CliError::cancelled()
            } else {
                error
            };
            let _ = output::failure(cli.format, &error);
            ExitCode::from(error.exit)
        }
    }
}
