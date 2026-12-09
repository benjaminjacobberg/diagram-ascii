//! Binary entry point; all logic lives in [`cli::run`].

mod cli;

/// Process entry point delegating to the CLI.
fn main() -> std::process::ExitCode {
    cli::run()
}
