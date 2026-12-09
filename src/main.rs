//! Binary entry point; all logic lives in [`diagram_ascii::cli::run`].

/// Process entry point delegating to the CLI.
fn main() -> std::process::ExitCode {
    diagram_ascii::cli::run()
}
